//! The robots' maps waiting for `POST /device/v1/maps`, one slot per robot.
//!
//! A map is a document, not a stream: a newer map from the same robot
//! replaces one not yet sent, and it is sent whole. Each is a file
//! `<serial>.<ms>.json` (written to a temporary name, synced, renamed), so it
//! survives a restart of the gateway; it is removed once the cloud has stored
//! it, and moved to `rejected/` with the reason if the cloud refuses it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The map slots, in `<uplink dir>/maps`.
#[derive(Clone, Debug)]
pub struct MapSlot {
    dir: PathBuf,
}

/// A map waiting to be sent.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingMap {
    /// The robot that mapped.
    pub source: String,
    /// Its `SiteMap` JSON, as the robot produced it.
    pub document: String,
    file: PathBuf,
}

/// A device serial as the cloud accepts it (4-32 of A-Z, 0-9, '-'); it is also the file name.
fn valid_serial(s: &str) -> bool {
    (4..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

/// (serial, ms) from `<serial>.<ms>.json`.
fn parse_name(path: &Path) -> Option<(String, i64)> {
    let name = path.file_name()?.to_str()?.strip_suffix(".json")?;
    let (serial, ms) = name.rsplit_once('.')?;
    Some((serial.to_string(), ms.parse().ok()?))
}

impl MapSlot {
    pub fn open(uplink_dir: &Path) -> io::Result<MapSlot> {
        let dir = uplink_dir.join("maps");
        fs::create_dir_all(dir.join("rejected"))?;
        Ok(MapSlot { dir })
    }

    fn entries(&self) -> io::Result<Vec<(String, i64, PathBuf)>> {
        let mut out = Vec::new();
        for e in fs::read_dir(&self.dir)? {
            let path = e?.path();
            if let Some((serial, ms)) = parse_name(&path) {
                out.push((serial, ms, path));
            }
        }
        Ok(out)
    }

    /// Keep `document` as `source`'s map to send, replacing an older one not yet sent.
    /// Only a site map with nothing beside it is kept (`SiteMap::parse_strict`):
    /// every map a robot or the gateway sends waits in a slot first.
    pub fn put(&self, source: &str, document: &str, now_ms: i64) -> io::Result<()> {
        if !valid_serial(source) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{source:?} is not a device serial")));
        }
        if document.len() > vigil_contract::MAX_SITEMAP_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("a {}-byte map is over the {}-byte SiteMap cap", document.len(), vigil_contract::MAX_SITEMAP_BYTES),
            ));
        }
        vigil_contract::SiteMap::parse_strict(document).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let older: Vec<PathBuf> = self.entries()?.into_iter().filter(|(s, _, _)| s == source).map(|(_, _, p)| p).collect();
        let mut ms = now_ms;
        while self.dir.join(format!("{source}.{ms}.json")).exists() {
            ms += 1;
        }
        let path = self.dir.join(format!("{source}.{ms}.json"));
        let tmp = path.with_extension("tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(document.as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &path)?;
        for p in older {
            match fs::remove_file(&p) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// The next map to send: each robot's newest, the one waiting longest first.
    pub fn next(&self) -> io::Result<Option<PendingMap>> {
        let mut newest: Vec<(String, i64, PathBuf)> = Vec::new();
        for (serial, ms, path) in self.entries()? {
            match newest.iter_mut().find(|(s, _, _)| *s == serial) {
                Some(n) if n.1 < ms => *n = (serial, ms, path),
                Some(_) => {}
                None => newest.push((serial, ms, path)),
            }
        }
        let Some((source, _, file)) = newest.into_iter().min_by_key(|(_, ms, _)| *ms) else { return Ok(None) };
        let document = fs::read_to_string(&file)?;
        Ok(Some(PendingMap { source, document, file }))
    }

    /// The cloud stored it.
    pub fn done(&self, map: &PendingMap) -> io::Result<()> {
        match fs::remove_file(&map.file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The cloud refused it: keep it with the reason, out of the queue.
    pub fn reject(&self, map: &PendingMap, reason: &str) -> io::Result<()> {
        let name = map.file.file_name().ok_or_else(|| io::Error::other("map file without a name"))?;
        let to = self.dir.join("rejected").join(name);
        match fs::rename(&map.file, &to) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        fs::write(to.with_extension("reason"), reason)
    }

    /// Maps waiting.
    pub fn len(&self) -> io::Result<usize> {
        let mut serials: Vec<String> = self.entries()?.into_iter().map(|(s, _, _)| s).collect();
        serials.sort();
        serials.dedup();
        Ok(serials.len())
    }

    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(name: &str) -> MapSlot {
        let d = std::env::temp_dir().join(format!("vigil-uplink-maps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        MapSlot::open(&d).unwrap()
    }

    /// A site map of one free cell for the space `space`, as JSON.
    fn doc(space: &str) -> String {
        let quality = r#"{"outcome":"Complete","durationS":1,"distanceM":1,"keyframes":1,"loopClosures":0,"odometryFallbacks":0,"freeM2":1,"backOnDock":true}"#;
        let places = r#"{"dock":[0,0,0],"bedId":null,"standingAtBed":null,"aidBedside":null,"waitPoint":null,"mattressM":null}"#;
        format!(
            r#"{{"format":"vigil-sitemap/1","spaceId":"{space}","robotId":"VRB-0001","occupancy":{{"origin":[0,0],"res":0.04,"w":1,"h":1,"cells":"f1"}},"ceilingHeightM":null,"rooms":[],"walls":[],"doors":[],"furniture":[],"zones":[],"places":{places},"sensors":[],"registration":null,"mesh":null,"quality":{quality}}}"#
        )
    }

    #[test]
    fn a_newer_map_replaces_the_unsent_one_and_robots_go_in_arrival_order() {
        let s = slot("order");
        s.put("VRB-0002", &doc("b1"), 100).unwrap();
        s.put("VRB-0001", &doc("a1"), 200).unwrap();
        s.put("VRB-0002", &doc("b2"), 300).unwrap();
        assert_eq!(s.len().unwrap(), 2);
        let first = s.next().unwrap().unwrap();
        assert_eq!((first.source.as_str(), first.document.clone()), ("VRB-0001", doc("a1")), "b's newest is newer than a's");
        s.done(&first).unwrap();
        let second = s.next().unwrap().unwrap();
        assert_eq!((second.source.as_str(), second.document.clone()), ("VRB-0002", doc("b2")));
        s.reject(&second, "maps come from robots").unwrap();
        assert!(s.is_empty().unwrap());
        assert!(s.dir.join("rejected").read_dir().unwrap().count() == 2, "the map and its reason are kept");
    }

    #[test]
    fn maps_survive_a_restart_and_odd_serials_are_refused() {
        let s = slot("restart");
        s.put("VRB-0001", &doc("apt-1"), 5).unwrap();
        let again = MapSlot::open(s.dir.parent().unwrap()).unwrap();
        assert_eq!(again.next().unwrap().unwrap().document, doc("apt-1"));
        assert!(s.put("../etc", &doc("x"), 6).is_err());
        assert!(s.put("vrb-1", &doc("x"), 6).is_err());
        let over = "x".repeat(vigil_contract::MAX_SITEMAP_BYTES + 1);
        assert!(s.put("VRB-0001", &over, 7).is_err(), "over the SiteMap cap");
        assert_eq!(again.next().unwrap().unwrap().document, doc("apt-1"), "the refused map did not replace the stored one");
    }

    /// The slot keeps only a site map, and one with nothing beside it (N-20):
    /// an image put next to the map, at the top or inside it, never waits here.
    #[test]
    fn only_a_site_map_with_nothing_beside_it_is_kept() {
        let s = slot("strict");
        let refused = |document: &str| {
            let e = s.put("VRB-0001", document, 8).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{e}");
            e.to_string()
        };
        assert!(refused("{}").contains("not a vigil-sitemap/1 document"));
        let extra = doc("apt-1").replacen(r#""format""#, r#""thumbnail":"iVBORw0KGgo=","format""#, 1);
        assert!(refused(&extra).contains("/thumbnail"));
        let nested = doc("apt-1").replacen(r#""cells":"f1""#, r#""cells":"f1","pixels":[0,255]"#, 1);
        assert!(refused(&nested).contains("/occupancy/pixels"));
        assert!(s.is_empty().unwrap(), "nothing refused was kept");
        s.put("VRB-0001", &doc("apt-1"), 9).unwrap();
        assert_eq!(s.next().unwrap().unwrap().document, doc("apt-1"));
    }
}
