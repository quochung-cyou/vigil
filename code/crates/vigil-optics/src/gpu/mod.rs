//! The GPU backend of `render::render`: the same deterministic signal,
//! range and class per pixel, computed by a wgpu compute shader on Vulkan
//! in f64 (`render.wgsl`). Sensor noise and the ADC stay on the CPU
//! (`sensor`), with the same seeded random numbers, so a capture differs
//! from a CPU-rendered one only by the shader's floating-point rounding
//! (tested in `tests`, and over a recording in `tests/gpu_parity.rs`).
//!
//! - **Scenes** are flattened per call (`flatten`): every object, primitive
//!   and triangle-mesh BVH of the frame, exactly as the CPU sees them.
//! - **Rays**: each camera's sample directions and lens factors are computed
//!   on the CPU in f64 with the camera's own `ray_dir` and `RelIllum`, then
//!   kept on the GPU (`RayCache`, bounded by `VIGIL_OPTICS_GPU_RAY_CACHE_MB`,
//!   default 2048), so a fixed ceiling camera uploads them once.
//! - **Batches**: `Gpu::render_batch` renders many cameras, each with its own
//!   scene (one per apartment), in one dispatch.
//!
//! The device is opened once per process on the first call, preferring a
//! discrete Vulkan adapter with 64-bit float shaders. If none exists the
//! call fails with the reason; nothing silently falls back to the CPU
//! (`backend` selects the backend explicitly).

pub mod flatten;
pub mod spirv;

use crate::camera::{Fisheye, RelIllum};
use crate::render::{Image, Lights, Pixel, Settings};
use crate::scene::Scene;
use crate::sensor::SensorParams;
use flatten::{camera_rays, Batch};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use wgpu::util::DeviceExt;

/// Shader source.
pub const SHADER_WGSL: &str = include_str!("render.wgsl");
/// Threads per workgroup (`@workgroup_size` in `render.wgsl`).
const WORKGROUP: u32 = 64;
/// How long the host waits for one submission before calling it a stall, s
/// [D]. One submission here is one image batch: seconds of GPU work (the
/// longest measured, a 1152 × 648 still, about 13 s). A wait this long means
/// the device will not finish it (a torn-down channel never signals: Xid 109
/// on the shared H100, 2026-11-12); it is reported (`wait_for`), not waited
/// out.
pub const GPU_WAIT_S: u64 = 300;

/// Wait for submission `index` and its callbacks, at most `GPU_WAIT_S`;
/// `what` names it in the error.
fn wait_for(device: &wgpu::Device, index: wgpu::SubmissionIndex, what: &dyn Fn() -> String) -> Result<(), String> {
    device
        .poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: Some(std::time::Duration::from_secs(GPU_WAIT_S)) })
        .map(|_| ())
        .map_err(|e| format!("GPU wait for {}: {e} (waited up to {GPU_WAIT_S} s)", what()))
}

/// One camera to render: the arguments of `render::render`.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    pub scene: &'a Scene,
    pub cam: &'a Fisheye,
    pub lights: &'a Lights,
    pub sensor: &'a SensorParams,
    pub settings: &'a Settings,
}

/// What the backend has done so far (for benchmarks and the run notes).
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Stats {
    pub batches: u64,
    pub cameras: u64,
    pub samples: u64,
    /// Time from upload to readback, summed over batches, s.
    pub gpu_wall_s: f64,
    /// The compute pass alone on the GPU (timestamp queries), s.
    pub kernel_s: f64,
    /// Rays, uploads and command encoding (after flattening), s.
    pub prep_s: f64,
    /// From submit until the readback is mapped, s (includes `kernel_s`).
    pub wait_s: f64,
    /// Time spent flattening scenes on the CPU, s.
    pub flatten_s: f64,
    /// Time spent computing camera rays on the CPU (cache misses), s.
    pub ray_gen_s: f64,
    pub ray_cache_hits: u64,
    pub ray_cache_misses: u64,
    /// Bytes uploaded (scenes, rays), and read back.
    pub upload_bytes: u64,
    pub readback_bytes: u64,
    /// Bytes currently held in this backend's GPU buffers (ray cache plus
    /// scratch buffers); the peak over the process.
    pub vram_bytes: u64,
    pub vram_peak_bytes: u64,
}

/// The opened device: adapter name, driver, and whether it is a real GPU.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DeviceInfo {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
}

struct RayEntry {
    buffer: Arc<wgpu::Buffer>,
    bytes: u64,
    last_used: u64,
}

/// Per-camera rays on the GPU, least recently used first out.
struct RayCache {
    map: HashMap<Vec<u64>, RayEntry>,
    bytes: u64,
    budget: u64,
    clock: u64,
}

/// A grow-only buffer reused between calls.
struct Scratch {
    buffer: Option<wgpu::Buffer>,
    capacity: u64,
}

impl Scratch {
    const fn new() -> Self {
        Scratch {
            buffer: None,
            capacity: 0,
        }
    }

    /// A buffer of at least `bytes`; returns it and the change in bytes held.
    fn get(&mut self, device: &wgpu::Device, label: &str, bytes: u64, usage: wgpu::BufferUsages) -> (&wgpu::Buffer, i64) {
        let mut delta = 0i64;
        if self.buffer.is_none() || self.capacity < bytes {
            let capacity = bytes.next_power_of_two().max(256);
            delta = capacity as i64 - self.capacity as i64;
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: capacity,
                usage,
                mapped_at_creation: false,
            }));
            self.capacity = capacity;
        }
        (self.buffer.as_ref().expect("allocated above"), delta)
    }
}

struct State {
    rays: RayCache,
    u: Scratch,
    f: Scratch,
    batch_rays: Scratch,
    out: Scratch,
    readback: Scratch,
    stats: Stats,
}

/// Flattening buffers reused between calls (`Gpu::arenas`).
#[derive(Default)]
struct Arena {
    batch: Batch,
    u: Vec<u32>,
    f: Vec<f64>,
}

/// GPU timestamps around the compute pass (used under the state lock).
struct Timestamps {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    period_ns: f64,
}

/// The GPU renderer of this process.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    info: DeviceInfo,
    max_binding: u64,
    timestamps: Option<Timestamps>,
    /// One arena per concurrent caller; flattening happens outside `state`.
    arenas: Mutex<Vec<Arena>>,
    state: Mutex<State>,
}

static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();

/// The process's GPU renderer, opened on first use.
pub fn context() -> Result<&'static Gpu, String> {
    GPU.get_or_init(Gpu::open).as_ref().map_err(Clone::clone)
}

fn ray_key(cam: &Fisheye, n: u32, rel: RelIllum) -> Vec<u64> {
    let v = |p: crate::geometry::V3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    let mut k = vec![
        cam.width as u64,
        cam.height as u64,
        cam.f_px.to_bits(),
        // The mapping's cubic term (`Fisheye::installed`): two lenses that differ only there trace other rays.
        cam.k3.to_bits(),
        cam.cx.to_bits(),
        cam.cy.to_bits(),
        n as u64,
        rel as u64,
    ];
    for p in [cam.position, cam.axis, cam.right, cam.down] {
        k.extend(v(p));
    }
    k
}

impl Gpu {
    fn open() -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no Vulkan adapter: {e}"))?;
        let ai = adapter.get_info();
        if ai.device_type == wgpu::DeviceType::Cpu {
            return Err(format!(
                "the only Vulkan adapter is a software rasteriser ({}); the GPU backend needs a GPU",
                ai.name
            ));
        }
        // f64 shaders, and SPIR-V passthrough for the NoContraction module (`spirv`).
        let needed = wgpu::Features::SHADER_F64 | wgpu::Features::PASSTHROUGH_SHADERS;
        if !adapter.features().contains(needed) {
            return Err(format!(
                "{} lacks {:?} (64-bit float shaders and SPIR-V passthrough)",
                ai.name,
                needed - adapter.features()
            ));
        }
        let limits = adapter.limits();
        let max_binding = limits.max_storage_buffer_binding_size as u64;
        // Kernel timing for the stats, where the device offers it.
        let timed = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vigil-optics"),
            required_features: if timed { needed | wgpu::Features::TIMESTAMP_QUERY } else { needed },
            required_limits: limits,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| format!("opening {}: {e}", ai.name))?;
        let entry = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vigil-optics"),
            entries: &[entry(0, true), entry(1, true), entry(2, true), entry(3, false)],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vigil-optics"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = compute_pipeline(&device, SHADER_WGSL, "main", (WORKGROUP, 1, 1), &pl)?;
        let timestamps = timed.then(|| Timestamps {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("vigil-optics pass"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("vigil-optics timestamps"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("vigil-optics timestamps readback"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period_ns: queue.get_timestamp_period() as f64,
        });
        let budget_mb: u64 = std::env::var("VIGIL_OPTICS_GPU_RAY_CACHE_MB")
            .ok()
            .map(|s| s.parse().map_err(|e| format!("VIGIL_OPTICS_GPU_RAY_CACHE_MB={s:?}: {e}")))
            .transpose()?
            .unwrap_or(2048);
        Ok(Gpu {
            info: DeviceInfo {
                name: ai.name,
                backend: format!("{:?}", ai.backend),
                device_type: format!("{:?}", ai.device_type),
                driver: ai.driver,
                driver_info: ai.driver_info,
            },
            device,
            queue,
            pipeline,
            layout,
            max_binding,
            timestamps,
            arenas: Mutex::new(Vec::new()),
            state: Mutex::new(State {
                rays: RayCache {
                    map: HashMap::new(),
                    bytes: 0,
                    budget: budget_mb << 20,
                    clock: 0,
                },
                u: Scratch::new(),
                f: Scratch::new(),
                batch_rays: Scratch::new(),
                out: Scratch::new(),
                readback: Scratch::new(),
                stats: Stats::default(),
            }),
        })
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    pub fn stats(&self) -> Stats {
        self.state.lock().expect("gpu state").stats.clone()
    }

    /// Render one camera (a batch of one).
    pub fn render(&self, job: &Job) -> Result<Image, String> {
        Ok(self.render_batch(std::slice::from_ref(job))?.pop().expect("one job, one image"))
    }

    /// Render every job in one dispatch; images in job order.
    pub fn render_batch(&self, jobs: &[Job]) -> Result<Vec<Image>, String> {
        if jobs.is_empty() {
            return Ok(Vec::new());
        }
        let mut arena = self.arenas.lock().map_err(|_| "gpu arenas poisoned".to_string())?.pop().unwrap_or_default();
        let result = self.render_batch_in(&mut arena, jobs);
        if let Ok(mut pool) = self.arenas.lock() {
            pool.push(arena);
        }
        result
    }

    fn render_batch_in(&self, arena: &mut Arena, jobs: &[Job]) -> Result<Vec<Image>, String> {
        // CPU part, outside the lock: flatten the scenes.
        let t0 = Instant::now();
        let Arena { batch, u, f } = arena;
        batch.clear();
        let mut samples_total: u64 = 0;
        let mut pixels_total: u64 = 0;
        let mut max_pixels: u32 = 0;
        let mut layout = Vec::with_capacity(jobs.len());
        // Cameras that look at the same scene (several room nodes in one
        // apartment) share its flattened objects.
        let mut flattened: Vec<(*const Scene, (u32, u32))> = Vec::new();
        for job in jobs {
            let n = job.settings.samples_per_axis.max(1);
            let pixels = job.cam.width as u64 * job.cam.height as u64;
            let samples = pixels * (n * n) as u64;
            let key = job.scene as *const Scene;
            let objects = match flattened.iter().find(|(k, _)| *k == key) {
                Some(&(_, range)) => range,
                None => {
                    let range = batch.push_scene(job.scene);
                    flattened.push((key, range));
                    range
                }
            };
            let pitch = job.cam.pixel_pitch_m();
            let to_e = job.sensor.responsivity_e_per_w() * pitch * pitch / (n * n) as f64;
            let ray_start = u32::try_from(samples_total).map_err(|_| "batch has over 2^32 samples".to_string())?;
            let out_start = u32::try_from(pixels_total).map_err(|_| "batch has over 2^32 pixels".to_string())?;
            batch.push_camera(objects, job.cam, job.lights, n, to_e, ray_start, out_start);
            layout.push((samples, pixels));
            samples_total += samples;
            pixels_total += pixels;
            max_pixels = max_pixels.max(u32::try_from(pixels).map_err(|_| "camera too large".to_string())?);
        }
        batch.finish_into(u, f);
        let (u, f) = (&*u, &*f);
        let flatten_s = t0.elapsed().as_secs_f64();

        let mut st = self.state.lock().map_err(|_| "gpu state poisoned".to_string())?;
        st.stats.flatten_s += flatten_s;
        let t1 = Instant::now();

        // Rays: cached per camera; a batch of several cameras copies them into one buffer.
        let mut ray_bufs = Vec::with_capacity(jobs.len());
        for job in jobs {
            ray_bufs.push(self.rays_for(&mut st, job)?);
        }
        let ray_bytes = samples_total * 4 * 8;
        let out_bytes = pixels_total * 4 * 4;
        let u_bytes = (u.len() * 4) as u64;
        let f_bytes = (f.len() * 8) as u64;
        for (what, b) in [("scene u32", u_bytes), ("scene f64", f_bytes), ("rays", ray_bytes), ("output", out_bytes)] {
            if b > self.max_binding {
                return Err(format!("{what} buffer of {b} bytes exceeds the device's {} byte binding limit; render fewer cameras per batch", self.max_binding));
            }
        }
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let mut grown = 0i64;
        let (ub, d) = st.u.get(&self.device, "vigil-optics scene u32", u_bytes, storage);
        grown += d;
        self.queue.write_buffer(ub, 0, as_bytes_u32(&u));
        let ub = ub.clone();
        let (fb, d) = st.f.get(&self.device, "vigil-optics scene f64", f_bytes, storage);
        grown += d;
        self.queue.write_buffer(fb, 0, as_bytes_f64(&f));
        let fb = fb.clone();
        let (ob, d) = st.out.get(
            &self.device,
            "vigil-optics output",
            out_bytes,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        grown += d;
        let ob = ob.clone();
        let (rb, d) = st.readback.get(
            &self.device,
            "vigil-optics readback",
            out_bytes,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        grown += d;
        let rb = rb.clone();
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("vigil-optics"),
        });
        let rays_binding: wgpu::Buffer = if ray_bufs.len() == 1 {
            (*ray_bufs[0]).clone()
        } else {
            let (bb, d) = st.batch_rays.get(&self.device, "vigil-optics batch rays", ray_bytes, storage);
            grown += d;
            let mut at = 0u64;
            for (rbuf, (samples, _)) in ray_bufs.iter().zip(&layout) {
                let bytes = samples * 32;
                encoder.copy_buffer_to_buffer(rbuf, 0, bb, at, Some(bytes));
                at += bytes;
            }
            bb.clone()
        };
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vigil-optics"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ub.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: fb.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: rays_binding.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: ob.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("vigil-optics render"),
                timestamp_writes: self.timestamps.as_ref().map(|t| wgpu::ComputePassTimestampWrites {
                    query_set: &t.set,
                    beginning_of_pass_write_index: Some(0),
                    end_of_pass_write_index: Some(1),
                }),
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(max_pixels.div_ceil(WORKGROUP), jobs.len() as u32, 1);
        }
        encoder.copy_buffer_to_buffer(&ob, 0, &rb, 0, Some(out_bytes));
        if let Some(t) = &self.timestamps {
            encoder.resolve_query_set(&t.set, 0..2, &t.resolve, 0);
            encoder.copy_buffer_to_buffer(&t.resolve, 0, &t.readback, 0, Some(16));
        }
        let prep_s = t1.elapsed().as_secs_f64();
        let t2 = Instant::now();
        let index = self.queue.submit([encoder.finish()]);
        let slice = rb.slice(0..out_bytes);
        let (tx, rx) = std::sync::mpsc::channel();
        let tx_ts = tx.clone();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        if let Some(t) = &self.timestamps {
            t.readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx_ts.send(r);
            });
        } else {
            drop(tx_ts);
        }
        wait_for(&self.device, index, &|| format!("a render batch of {} cameras ({max_pixels} pixels at most)", jobs.len()))?;
        for _ in 0..1 + self.timestamps.is_some() as usize {
            rx.recv()
                .map_err(|_| "GPU readback callback dropped".to_string())?
                .map_err(|e| format!("GPU readback: {e}"))?;
        }
        let words: Vec<u32> = {
            let view = slice.get_mapped_range().map_err(|e| format!("GPU readback view: {e}"))?;
            view.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
        };
        rb.unmap();
        let kernel_s = match &self.timestamps {
            Some(t) => {
                let ticks: [u64; 2] = {
                    let view = t.readback.slice(..).get_mapped_range().map_err(|e| format!("timestamps: {e}"))?;
                    let v: &[u64] = bytemuck::cast_slice(&view);
                    [v[0], v[1]]
                };
                t.readback.unmap();
                ticks[1].saturating_sub(ticks[0]) as f64 * t.period_ns * 1e-9
            }
            None => 0.0,
        };
        let wait_s = t2.elapsed().as_secs_f64();

        let mut images = Vec::with_capacity(jobs.len());
        let mut at = 0usize;
        for (job, (_, pixels)) in jobs.iter().zip(&layout) {
            let n = *pixels as usize;
            let px = words[at * 4..(at + n) * 4]
                .chunks_exact(4)
                .map(|w| Pixel {
                    signal_e: f32::from_bits(w[0]),
                    moon_e: f32::from_bits(w[1]),
                    range_m: f32::from_bits(w[2]),
                    class: w[3] as u8,
                })
                .collect();
            images.push(Image {
                width: job.cam.width as usize,
                height: job.cam.height as usize,
                px,
            });
            at += n;
        }
        let s = &mut st.stats;
        s.batches += 1;
        s.cameras += jobs.len() as u64;
        s.samples += samples_total;
        s.gpu_wall_s += t1.elapsed().as_secs_f64();
        s.kernel_s += kernel_s;
        s.prep_s += prep_s;
        s.wait_s += wait_s;
        s.upload_bytes += u_bytes + f_bytes;
        s.readback_bytes += out_bytes;
        s.vram_bytes = (s.vram_bytes as i64 + grown) as u64;
        s.vram_peak_bytes = s.vram_peak_bytes.max(s.vram_bytes);
        Ok(images)
    }

    /// The camera's rays on the GPU, from the cache or computed and uploaded now.
    fn rays_for(&self, st: &mut State, job: &Job) -> Result<Arc<wgpu::Buffer>, String> {
        let n = job.settings.samples_per_axis.max(1);
        let key = ray_key(job.cam, n, job.settings.rel_illum);
        st.rays.clock += 1;
        let clock = st.rays.clock;
        if let Some(e) = st.rays.map.get_mut(&key) {
            e.last_used = clock;
            st.stats.ray_cache_hits += 1;
            return Ok(e.buffer.clone());
        }
        st.stats.ray_cache_misses += 1;
        let t = Instant::now();
        let rays = camera_rays(job.cam, n, job.settings.rel_illum);
        st.stats.ray_gen_s += t.elapsed().as_secs_f64();
        let bytes = (rays.len() * 8) as u64;
        if bytes > self.max_binding {
            return Err(format!(
                "camera {}×{} at {n}×{n} samples needs {bytes} bytes of rays, over the device's {} byte binding limit",
                job.cam.width, job.cam.height, self.max_binding
            ));
        }
        // Make room: drop least recently used entries until this one fits the budget.
        while st.rays.bytes + bytes > st.rays.budget && !st.rays.map.is_empty() {
            let oldest = st
                .rays
                .map
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
                .expect("non-empty");
            let e = st.rays.map.remove(&oldest).expect("present");
            st.rays.bytes -= e.bytes;
            st.stats.vram_bytes -= e.bytes;
        }
        let buffer = Arc::new(self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vigil-optics camera rays"),
            contents: as_bytes_f64(&rays),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        }));
        st.stats.upload_bytes += bytes;
        st.stats.vram_bytes += bytes;
        st.stats.vram_peak_bytes = st.stats.vram_peak_bytes.max(st.stats.vram_bytes);
        st.rays.bytes += bytes;
        st.rays.map.insert(
            key,
            RayEntry {
                buffer: buffer.clone(),
                bytes,
                last_used: clock,
            },
        );
        Ok(buffer)
    }
}

/// A compute pipeline for `wgsl`'s entry point `entry`, compiled through
/// `spirv::compile` (every float operation NoContraction) and loaded as a
/// SPIR-V passthrough module, with an explicit layout (passthrough modules
/// carry no reflection).
pub(crate) fn compute_pipeline(
    device: &wgpu::Device,
    wgsl: &str,
    entry: &str,
    workgroup: (u32, u32, u32),
    layout: &wgpu::PipelineLayout,
) -> Result<wgpu::ComputePipeline, String> {
    let words = spirv::compile(wgsl, entry)?;
    // SAFETY: the SPIR-V is naga's own output for a module naga validated,
    // changed only by adding NoContraction decorations (valid on every
    // decorated instruction); its bindings match `layout` (checked by the
    // driver's pipeline creation, and by the tests rendering through it).
    let module = unsafe {
        device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
            label: Some(entry),
            entry_points: std::borrow::Cow::Owned(vec![wgpu::PassthroughShaderEntryPoint {
                name: entry.to_string().into(),
                workgroup_size: workgroup,
            }]),
            spirv: Some(std::borrow::Cow::Owned(words)),
            ..Default::default()
        })
    };
    Ok(device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    }))
}

fn as_bytes_u32(v: &[u32]) -> &[u8] {
    bytemuck::cast_slice(v)
}

fn as_bytes_f64(v: &[f64]) -> &[u8] {
    bytemuck::cast_slice(v)
}

#[cfg(test)]
mod tests;
