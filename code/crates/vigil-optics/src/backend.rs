//! Which renderer computes the noise-free signal: the CPU reference
//! (`render::render_cpu`) or the GPU (`gpu`, same physics in f64 on Vulkan).
//!
//! Selected once per process by `VIGIL_OPTICS_BACKEND=cpu|gpu` (default
//! `cpu`), or by `set` before the first render. Choosing `gpu` on a machine
//! without a suitable GPU is an error at the first render, not a silent
//! switch to the CPU.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Cpu,
    Gpu,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::Cpu => "cpu",
            Backend::Gpu => "gpu",
        }
    }

    pub fn parse(s: &str) -> Result<Backend, String> {
        match s {
            "cpu" => Ok(Backend::Cpu),
            "gpu" => Ok(Backend::Gpu),
            other => Err(format!("unknown renderer backend {other:?} (cpu or gpu)")),
        }
    }
}

/// 0 = not chosen yet, 1 = CPU, 2 = GPU.
static CHOSEN: AtomicU8 = AtomicU8::new(0);

/// The backend in use: `set`'s choice, else `VIGIL_OPTICS_BACKEND`, else CPU.
pub fn get() -> Backend {
    match CHOSEN.load(Ordering::Acquire) {
        1 => Backend::Cpu,
        2 => Backend::Gpu,
        _ => {
            let b = match std::env::var("VIGIL_OPTICS_BACKEND") {
                Ok(s) => Backend::parse(&s).unwrap_or_else(|e| panic!("VIGIL_OPTICS_BACKEND: {e}")),
                Err(_) => Backend::Cpu,
            };
            set(b);
            b
        }
    }
}

/// Choose the backend for this process.
pub fn set(b: Backend) {
    CHOSEN.store(
        match b {
            Backend::Cpu => 1,
            Backend::Gpu => 2,
        },
        Ordering::Release,
    );
}
