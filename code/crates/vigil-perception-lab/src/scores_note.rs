//! What every published VigilNet score carries on the website beside its
//! number: nothing. The published scores (docs/results/perception_v2.md,
//! perception/models/perception_eval.json, web/public/perception/report.json)
//! are the shipped perception's, the shipped int8 model under
//! `PerceptionConfig::default()`, measured once on a fresh test set
//! (docs/results/perception_m1_test_registration.md), so no fact about them
//! needs a note. A test writes the empty note for the site
//! (web/src/data/contract/generated/perceptionScoresNote.json), and the test
//! below holds the published scores to what ships.

#[cfg(test)]
mod tests {
    /// The note for the website, next to the TS bindings, written by the
    /// same `cargo test` that writes them: empty.
    #[test]
    fn write_the_scores_note_for_the_web() {
        let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") else {
            panic!("TS_RS_EXPORT_DIR is set by code/.cargo/config.toml");
        };
        let path = std::path::Path::new(&dir).join("perceptionScoresNote.json");
        std::fs::write(&path, "{}\n").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    fn read(path: &str) -> Vec<u8> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(path);
        std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    /// The published scores name what ships: perception_v2.md's frozen
    /// configuration is `PerceptionConfig::default()` in its Debug form, and
    /// perception_eval.json's model (`spec.modelSha256`) is the shipped int8's,
    /// the sha256 of perception/models/vigilnet_int8.onnx.
    #[test]
    fn the_published_scores_name_the_shipped_configuration_and_model() {
        let doc = String::from_utf8(read("docs/results/perception_v2.md")).unwrap();
        let frozen = doc
            .lines()
            .find(|l| l.starts_with("**Frozen configuration**"))
            .expect("perception_v2.md states its frozen configuration");
        let shipped = format!("`{:?}`", vigil_perception::PerceptionConfig::default());
        assert!(frozen.contains(&shipped), "the page's configuration is not the shipped one: {frozen}");
        let report: serde_json::Value = serde_json::from_slice(&read("perception/models/perception_eval.json")).unwrap();
        let int8 = crate::cloud_file::sha256_hex(&read("perception/models/vigilnet_int8.onnx"));
        assert_eq!(report["spec"]["modelSha256"].as_str(), Some(int8.as_str()), "the report's model is not the shipped int8");
    }
}
