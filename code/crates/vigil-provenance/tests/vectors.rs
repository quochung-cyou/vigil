//! The stamp rules as tools/provenance/stamp_vectors.json writes them, the same file
//! tools/provenance/test_stamp.py runs through stamp.py and stamp.sh.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vigil_provenance::{inputs_in, recorded_command_in, stamp_from, tree_root};

fn vectors() -> Value {
    let path = tree_root().join("tools/provenance/stamp_vectors.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The vectors' fixture tree, made under the system temporary directory and removed on drop.
struct Fixture {
    base: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str, spec: &Value) -> Fixture {
        let base =
            std::env::temp_dir().join(format!("vigil-provenance-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("tree");
        let write = |dir: &Path, files: &Value| {
            for (rel, content) in files.as_object().expect("an object of path: content") {
                let p = dir.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, content.as_str().unwrap()).unwrap();
            }
        };
        std::fs::create_dir_all(&root).unwrap();
        write(&root, &spec["files"]);
        write(&base, &spec["outside"]);
        for (rel, target) in spec["symlinks"].as_object().unwrap() {
            std::os::unix::fs::symlink(target.as_str().unwrap(), root.join(rel)).unwrap();
        }
        Fixture {
            base: base.canonicalize().unwrap(),
            root: root.canonicalize().unwrap(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn name(case: &Value) -> &str {
    case["name"].as_str().expect("every case has a name")
}

/// A refusal's message contains the case's phrase; an accepted case gives `want`.
fn expect<T: std::fmt::Debug + PartialEq>(
    case: &Value,
    got: Result<T, String>,
    want: impl FnOnce(&Value) -> T,
    key: &str,
) {
    let n = name(case);
    match (&case[key], &case["refused"]) {
        (Value::Null, Value::String(why)) => {
            let e = got.expect_err(n);
            assert!(
                e.contains(why.as_str()),
                "{n}: the refusal does not say {why:?}: {e}"
            );
        }
        (w, Value::Null) if !w.is_null() => assert_eq!(got.expect(n), want(w), "{n}"),
        _ => panic!("{n}: a case gives exactly one of {key:?} and \"refused\""),
    }
}

#[test]
fn the_tree_root_is_the_tree_this_crate_was_built_from() {
    assert!(tree_root()
        .join("code/crates/vigil-provenance/Cargo.toml")
        .is_file());
    assert!(tree_root().join("tools/provenance/stamp.py").is_file());
}

#[test]
fn stamps_follow_the_shared_vectors() {
    let v = vectors();
    let cases = v["stamp"].as_array().unwrap();
    assert!(cases.len() >= 20);
    for case in cases {
        let got = stamp_from(
            case["commit"].as_str(),
            case["env"].as_str(),
            case["draft"].as_bool().unwrap(),
        )
        .map(|s| Value::Object(s.fields()));
        expect(case, got, |w| w.clone(), "stamp");
    }
}

#[test]
fn inputs_follow_the_shared_vectors() {
    let v = vectors();
    let fx = Fixture::new("inputs", &v["fixture"]);
    for case in v["inputs"].as_array().unwrap() {
        let paths: Vec<PathBuf> = case["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| fx.root.join(p.as_str().unwrap()))
            .collect();
        let want = |w: &Value| -> BTreeMap<String, String> {
            w.as_object()
                .unwrap()
                .iter()
                .map(|(k, s)| (k.clone(), s.as_str().unwrap().to_string()))
                .collect()
        };
        expect(case, inputs_in(&fx.root, &paths), want, "inputs");
    }
}

#[test]
fn commands_follow_the_shared_vectors() {
    let v = vectors();
    let fx = Fixture::new("command", &v["fixture"]);
    let (root, out) = (fx.root.to_str().unwrap(), fx.base.to_str().unwrap());
    for case in v["command"].as_array().unwrap() {
        let argv = case["argv"].as_array().unwrap().iter().map(|a| {
            a.as_str()
                .unwrap()
                .replace("{root}", root)
                .replace("{out}", out)
        });
        let cwd = fx.root.join(case["cwd"].as_str().unwrap());
        let got = recorded_command_in(&fx.root, &cwd, argv);
        assert_eq!(got, case["command"].as_str().unwrap(), "{}", name(case));
    }
}
