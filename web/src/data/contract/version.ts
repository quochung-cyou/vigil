/**
 * Contract version this website understands.
 *
 * Mirrors `vigil_contract::CONTRACT_VERSION` in
 * `code/crates/vigil-contract/src/recording.rs` (ts-rs exports types, not
 * constants). Bump both together on any breaking change; recordings and live
 * gateways announcing another version are rejected with a clear message.
 */
export const CONTRACT_VERSION = 1;
