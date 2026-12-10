//! WGSL → SPIR-V with every floating-point arithmetic result decorated
//! `NoContraction`, so the driver keeps each operation separately rounded,
//! as the CPU reference (Rust, IEEE 754, no fused multiply-add) does.
//!
//! Why: SPIR-V lets a driver fuse a·b + c into one FMA unless the multiply
//! is marked `NoContraction` (SPIR-V spec, decoration 42), and the NVIDIA
//! driver does so (test `products_are_not_fused_into_fma`). WGSL has no way
//! to say this and naga's SPIR-V writer never emits the decoration, so the
//! shader is compiled here with naga (the version wgpu uses) and the
//! decorations are added to the binary, which is then loaded as a
//! passthrough module (`Features::PASSTHROUGH_SHADERS`, Vulkan).

/// SPIR-V opcodes (SPIR-V 1.6 unified specification, §3.52).
mod op {
    pub const SOURCE_CONTINUED: u32 = 2;
    pub const SOURCE: u32 = 3;
    pub const SOURCE_EXTENSION: u32 = 4;
    pub const NAME: u32 = 5;
    pub const MEMBER_NAME: u32 = 6;
    pub const STRING: u32 = 7;
    pub const LINE: u32 = 8;
    pub const EXTENSION: u32 = 10;
    pub const EXT_INST_IMPORT: u32 = 11;
    pub const MEMORY_MODEL: u32 = 14;
    pub const ENTRY_POINT: u32 = 15;
    pub const EXECUTION_MODE: u32 = 16;
    pub const CAPABILITY: u32 = 17;
    pub const DECORATE: u32 = 71;
    pub const MEMBER_DECORATE: u32 = 72;
    pub const DECORATION_GROUP: u32 = 73;
    pub const GROUP_DECORATE: u32 = 74;
    pub const GROUP_MEMBER_DECORATE: u32 = 75;
    pub const NO_LINE: u32 = 317;
    pub const MODULE_PROCESSED: u32 = 330;
    pub const EXECUTION_MODE_ID: u32 = 331;
    pub const DECORATE_ID: u32 = 332;
    pub const DECORATE_STRING: u32 = 5632;
    pub const MEMBER_DECORATE_STRING: u32 = 5633;
    /// Floating-point arithmetic whose results get NoContraction.
    pub const F_ARITH: [u32; 10] = [
        129, // OpFAdd
        131, // OpFSub
        133, // OpFMul
        136, // OpFDiv
        142, // OpVectorTimesScalar
        143, // OpMatrixTimesScalar
        144, // OpVectorTimesMatrix
        145, // OpMatrixTimesVector
        146, // OpMatrixTimesMatrix
        148, // OpDot
    ];
}
/// Decoration NoContraction.
const NO_CONTRACTION: u32 = 42;
const HEADER_WORDS: usize = 5;

/// Instructions allowed before the decorations' end in a module's logical
/// layout (capabilities through annotations, SPIR-V spec §2.4).
fn preamble(opcode: u32) -> bool {
    use op::*;
    matches!(
        opcode,
        SOURCE_CONTINUED
            | SOURCE
            | SOURCE_EXTENSION
            | NAME
            | MEMBER_NAME
            | STRING
            | LINE
            | EXTENSION
            | EXT_INST_IMPORT
            | MEMORY_MODEL
            | ENTRY_POINT
            | EXECUTION_MODE
            | CAPABILITY
            | DECORATE
            | MEMBER_DECORATE
            | DECORATION_GROUP
            | GROUP_DECORATE
            | GROUP_MEMBER_DECORATE
            | NO_LINE
            | MODULE_PROCESSED
            | EXECUTION_MODE_ID
            | DECORATE_ID
            | DECORATE_STRING
            | MEMBER_DECORATE_STRING
    )
}

/// The module with `OpDecorate %r NoContraction` for every result `%r` of a
/// floating-point arithmetic instruction, appended to the annotations.
pub fn no_contraction(words: &[u32]) -> Result<Vec<u32>, String> {
    if words.len() < HEADER_WORDS || words[0] != 0x0723_0203 {
        return Err("not a SPIR-V module".into());
    }
    let mut ids = Vec::new();
    let mut insert_at = None;
    let mut i = HEADER_WORDS;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        let opcode = words[i] & 0xffff;
        if count == 0 || i + count > words.len() {
            return Err(format!("malformed instruction at word {i}"));
        }
        if insert_at.is_none() && !preamble(opcode) {
            insert_at = Some(i);
        }
        if op::F_ARITH.contains(&opcode) {
            // <result type> <result id> <operands>...
            ids.push(words[i + 2]);
        }
        i += count;
    }
    let at = insert_at.ok_or("module has no types or functions")?;
    let mut out = Vec::with_capacity(words.len() + 3 * ids.len());
    out.extend_from_slice(&words[..at]);
    for id in ids {
        out.extend([(3 << 16) | op::DECORATE, id, NO_CONTRACTION]);
    }
    out.extend_from_slice(&words[at..]);
    Ok(out)
}

/// Compile `wgsl`'s compute entry point `entry` to SPIR-V 1.3, with every
/// floating-point operation decorated NoContraction.
pub fn compile(wgsl: &str, entry: &str) -> Result<Vec<u32>, String> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::FLOAT64)
        .validate(&module)
        .map_err(|e| e.emit_to_string(wgsl))?;
    let options = naga::back::spv::Options {
        lang_version: (1, 3),
        ..Default::default()
    };
    let pipeline = naga::back::spv::PipelineOptions {
        shader_stage: naga::ShaderStage::Compute,
        entry_point: entry.into(),
    };
    let words = naga::back::spv::write_vec(&module, &info, &options, Some(&pipeline)).map_err(|e| e.to_string())?;
    no_contraction(&words)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernel compiles, and every float multiply/add result is decorated.
    #[test]
    fn decorates_every_float_operation() {
        let src = "@group(0) @binding(0) var<storage, read_write> X: array<f64>;\n\
                   @compute @workgroup_size(1) fn main() { X[0] = X[1] * X[2] + X[3] - X[4]; }";
        let words = compile(src, "main").expect("compiles");
        let (mut decorated, mut arith) = (Vec::new(), Vec::new());
        let mut i = HEADER_WORDS;
        while i < words.len() {
            let (count, opcode) = ((words[i] >> 16) as usize, words[i] & 0xffff);
            if opcode == op::DECORATE && count == 3 && words[i + 2] == NO_CONTRACTION {
                decorated.push(words[i + 1]);
            }
            if op::F_ARITH.contains(&opcode) {
                arith.push(words[i + 2]);
            }
            i += count;
        }
        assert!(arith.len() >= 3, "mul, add, sub: {arith:?}");
        for id in &arith {
            assert!(decorated.contains(id), "%{id} not decorated");
        }
    }

    #[test]
    fn rejects_non_spirv() {
        assert!(no_contraction(&[1, 2, 3, 4, 5, 6]).is_err());
    }
}
