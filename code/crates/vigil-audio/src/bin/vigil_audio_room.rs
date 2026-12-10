//! Can the resident and the carer understand each other? Reverberation and
//! STI of the care-home bedroom for the product's two audio paths.
//!
//! usage: vigil_audio_room --layout wing_night.json --out room.json --md room.md
//!
//! - The room is apt-1's bedroom from the layout (its polygon, ceiling height,
//!   window, bed and armchair). Each wall absorbs as its construction's
//!   material (the layout's `construction`, concrete or plasterboard; a
//!   layout with a wall that states none is refused); every absorption value
//!   comes from data/absorption.json (PTB).
//! - Paths:
//!   1. room-node speaker (its centre from vigil_hw::room::speaker_pose: the
//!      bottom face of the corner unit, facing down) to the resident's ear
//!      lying in bed;
//!   2. robot head speaker to a resident lying on the floor, at the fall
//!      position and robot pose of the night recording (t = 180 s).
//!   By reciprocity the same responses hold for the resident's voice to the
//!   microphones.
//! - Speech at 60 dB(A) at the listener against the WHO night guideline of
//!   30 dB(A) in bedrooms gives a 30 dB SNR in every band [D]. That is above the
//!   STI's +15 dB clip, so the noise term does not lower the result.
//! - Each path is scored twice: a wideband channel (all bands), and G.711,
//!   where bands whose centre is outside 300-3400 Hz carry no speech.

use serde_json::{json, Value};
use vigil_contract::{check_constructions, Layout, P2040Material};

use vigil_audio::acoustics::{image_source_echogram, t30, Room, BANDS_HZ, NB};
use vigil_audio::sti::sti;

fn arg(n: &str) -> Option<String> {
    let mut it = std::env::args();
    while let Some(a) = it.next() {
        if a == n {
            return it.next();
        }
    }
    None
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn alpha(table: &Value, key: &str) -> [f64; NB] {
    let a = table["materials"][key]["alpha"].as_array().unwrap_or_else(|| panic!("material {key}"));
    let mut out = [0.0; NB];
    for (i, v) in a.iter().enumerate() {
        out[i] = v.as_f64().unwrap();
    }
    out
}

/// The recording's layout, if every wall states a construction that fits it
/// (vigil-contract `check_constructions`); else its message.
fn checked_layout(l: &Value) -> Result<Layout, String> {
    let layout: Layout = serde_json::from_value(l.clone()).map_err(|e| format!("not a layout: {e}"))?;
    check_constructions(&layout)?;
    Ok(layout)
}

/// The absorption entry (data/absorption.json) of wall `id`'s construction.
fn wall_absorber(layout: &Layout, id: &str) -> &'static str {
    let w = layout.walls.iter().find(|w| w.id == id).unwrap_or_else(|| panic!("no wall {id}"));
    match w.construction.expect("checked_layout").material {
        P2040Material::Concrete => "concreteWallPainted",
        P2040Material::Plasterboard => "plasterboardPartition",
    }
}

fn main() {
    let layout_path = arg("--layout").expect("--layout");
    let out = arg("--out").expect("--out");
    let md = arg("--md").expect("--md");
    let layout_bytes = std::fs::read(&layout_path).unwrap();
    let rec: Value = serde_json::from_slice(&layout_bytes).unwrap();
    let table: Value = serde_json::from_str(vigil_audio::ABSORPTION_JSON).unwrap();
    let l = &rec["layout"];
    let layout = checked_layout(l).unwrap_or_else(|e| {
        eprintln!("vigil_audio_room: {layout_path}: {e}");
        std::process::exit(1)
    });
    let room_id = "apt-1/bedroom";
    let poly: Vec<[f64; 2]> = l["rooms"].as_array().unwrap().iter().find(|r| r["id"] == room_id).unwrap()["polygon"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()])
        .collect();
    let (x0, x1) = poly.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
    let (y0, y1) = poly.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    let h = l["ceilingHeightM"].as_f64().unwrap();
    let size = [x1 - x0, y1 - y0, h];
    // Which wall lies on each side of the room, and what is on it.
    let walls = l["walls"].as_array().unwrap();
    let on_side = |side: usize| -> Vec<&Value> {
        walls
            .iter()
            .filter(|w| {
                let (ax, ay, bx, by) = (w["a"][0].as_f64().unwrap(), w["a"][1].as_f64().unwrap(), w["b"][0].as_f64().unwrap(), w["b"][1].as_f64().unwrap());
                let eq = |a: f64, b: f64| (a - b).abs() < 0.07;
                match side {
                    0 => eq(ax, x0) && eq(bx, x0) && ay.min(by) < y1 && ay.max(by) > y0,
                    1 => eq(ax, x1) && eq(bx, x1) && ay.min(by) < y1 && ay.max(by) > y0,
                    2 => eq(ay, y0) && eq(by, y0) && ax.min(bx) < x1 && ax.max(bx) > x0,
                    _ => eq(ay, y1) && eq(by, y1) && ax.min(bx) < x1 && ax.max(bx) > x0,
                }
            })
            .collect()
    };
    let curtain = alpha(&table, "curtainLight");
    let mut surf = [[0.0; NB]; 6];
    let mut sides = Vec::new();
    for side in 0..4 {
        let ws = on_side(side);
        let w = ws.first().unwrap_or_else(|| panic!("no wall on side {side}"));
        let id = w["id"].as_str().unwrap();
        let absorber = wall_absorber(&layout, id);
        let base = alpha(&table, absorber);
        let side_len = if side < 2 { size[1] } else { size[0] };
        let area = side_len * h;
        // Windows on this wall inside the room's extent: glass with a curtain drawn over it at night [D].
        let mut win = 0.0;
        for o in l["openings"].as_array().unwrap() {
            if ws.iter().any(|w| w["id"] == o["wallId"]) && o["kind"] == "Window" {
                win += o["widthM"].as_f64().unwrap() * o["heightM"].as_f64().unwrap();
            }
        }
        let win = win.min(area);
        for b in 0..NB {
            // At night the curtain is drawn over the window: the curtain faces the room [D].
            surf[side][b] = ((area - win) * base[b] + win * curtain[b]) / area;
        }
        sides.push(json!({"side": side, "wall": id, "material": absorber, "windowM2": win}));
    }
    surf[4] = alpha(&table, "linoleumOnConcrete");
    surf[5] = alpha(&table, "plasterboardCeiling");
    // Furniture inside the room.
    let bed_a = alpha(&table, "bedWithDuvet");
    let chair_a = alpha(&table, "upholsteredChair");
    let mut furn = [0.0; NB];
    let mut furniture = Vec::new();
    for f in l["furniture"].as_array().unwrap() {
        let p = [f["position"][0].as_f64().unwrap(), f["position"][1].as_f64().unwrap()];
        if !(p[0] > x0 && p[0] < x1 && p[1] > y0 && p[1] < y1) {
            continue;
        }
        let area = f["sizeM"][0].as_f64().unwrap() * f["sizeM"][1].as_f64().unwrap();
        let a = match f["kind"].as_str().unwrap() {
            "Bed" => bed_a,
            "Armchair" => chair_a,
            _ => continue,
        };
        for b in 0..NB {
            furn[b] += area * a[b];
        }
        furniture.push(json!({"id": f["id"], "kind": f["kind"], "topAreaM2": area}));
    }
    let room = Room { size, alpha: surf, furniture_m2: furn, temperature_c: 22.0, humidity_percent: 50.0 };
    let local = |p: [f64; 3]| [p[0] - x0, p[1] - y0, p[2]];
    // The room node's speaker as installed (vigil-hw, the one source of device geometry).
    let (speaker, _facing) = vigil_hw::room::speaker_pose(&vigil_hw::room::INSTALL);
    let paths = [
        ("roomNodeToBed", "room-node speaker (bottom face of the corner unit) → resident lying in bed", local(speaker), local([0.40, 2.75, 0.75])),
        ("robotToFloor", "robot head speaker → resident lying on the floor (night recording, t = 180 s)", local([3.60, 1.91, 1.13]), local([3.61, 2.56, 0.15])),
    ];
    let snr = [30.0; NB];
    let wide = [true; NB];
    let narrow: [bool; NB] = std::array::from_fn(|k| BANDS_HZ[k] >= vigil_audio::g711::PASSBAND_HZ.0 && BANDS_HZ[k] <= vigil_audio::g711::PASSBAND_HZ.1);
    let (sab, eyr) = room.rt60_formulas();
    let mut results = Vec::new();
    let mut t30s = [f64::NAN; NB];
    for (key, label, s, r) in paths {
        let eg = image_source_echogram(&room, s, r, 0.001, 1.5);
        if key == "roomNodeToBed" {
            for b in 0..NB {
                t30s[b] = t30(&eg.bands[b], eg.dt).unwrap_or(f64::NAN);
            }
        }
        let w = sti(&eg, &snr, &wide);
        let n = sti(&eg, &snr, &narrow);
        // First-order reflections: mirror the source in each surface; the reflection point is where
        // the line from the image to the listener crosses that surface. Level relative to the direct
        // sound at 1 kHz: (1 - alpha) * d0^2 / d^2.
        let c = vigil_audio::acoustics::speed_of_sound(room.temperature_c);
        let k1 = BANDS_HZ.iter().position(|&f| f == 1000.0).unwrap();
        let names = ["x0", "x1", "y0", "y1", "floor", "ceiling"];
        let d0 = eg.direct_distance_m;
        let mut rays = Vec::new();
        for (wall, name) in names.iter().enumerate() {
            let axis = wall / 2;
            let plane = if wall % 2 == 0 { 0.0 } else { room.size[axis] };
            let mut img = s;
            img[axis] = 2.0 * plane - s[axis];
            let t = (plane - img[axis]) / (r[axis] - img[axis]);
            let point: [f64; 3] = std::array::from_fn(|i| img[i] + t * (r[i] - img[i]));
            let d = ((img[0] - r[0]).powi(2) + (img[1] - r[1]).powi(2) + (img[2] - r[2]).powi(2)).sqrt();
            let level = 10.0 * ((1.0 - room.alpha[wall][k1]) * d0 * d0 / (d * d)).log10();
            rays.push(json!({"surface": name, "point": point, "delayMs": 1000.0 * (d - d0) / c, "levelDb": level}));
        }
        results.push(json!({"path": key, "label": label, "distanceM": d0, "source": s, "receiver": r, "firstOrder": rays, "stiWideband": w.sti, "stiG711": n.sti, "mtiWideband": w.mti}));
    }
    let report = json!({
        "tool": "vigil_audio_room",
        "command": std::env::args().collect::<Vec<_>>().join(" "),
        "inputs": {"layout": {"path": layout_path, "sha256": sha256(&layout_bytes)}, "absorption": {"sha256": sha256(vigil_audio::ABSORPTION_JSON.as_bytes()), "ptbZipSha256": table["zipSha256"]}},
        "room": {"id": room_id, "sizeM": size, "volumeM3": room.volume(), "sides": sides, "furniture": furniture},
        "bandsHz": BANDS_HZ,
        "rt60": {"t30ImageSource": t30s, "sabine": sab, "eyring": eyr},
        "snrDbAssumed": "30 dB in every band: 60 dB(A) speech at the listener vs the WHO 30 dB(A) bedroom night guideline [D]",
        "stiNote": "STI per IEC 60268-16 indirect method, male weights, without the level-dependent masking terms",
        "paths": results,
    });
    std::fs::write(&out, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    // Markdown summary, generated from the same numbers.
    let mut m = String::new();
    m.push_str(&format!("# Bedroom acoustics ({room_id})\n\nGenerated by `vigil_audio_room` from `{}` (sha256 `{}`) and the PTB material table. Do not edit by hand.\n\n", layout_path, &sha256(&layout_bytes)[..12]));
    m.push_str(&format!("Room {:.2} × {:.2} × {:.2} m ({:.1} m³).\n\n| band (Hz) | T30 image source (s) | Sabine (s) | Eyring (s) |\n|---|---|---|---|\n", size[0], size[1], size[2], room.volume()));
    for b in 0..NB {
        m.push_str(&format!("| {} | {:.2} | {:.2} | {:.2} |\n", BANDS_HZ[b], t30s[b], sab[b], eyr[b]));
    }
    m.push_str("\n| path | distance (m) | STI wideband | STI G.711 |\n|---|---|---|---|\n");
    for r in report["paths"].as_array().unwrap() {
        m.push_str(&format!("| {} | {:.2} | {:.2} | {:.2} |\n", r["label"].as_str().unwrap(), r["distanceM"].as_f64().unwrap(), r["stiWideband"].as_f64().unwrap(), r["stiG711"].as_f64().unwrap()));
    }
    m.push_str("\nSTI per IEC 60268-16 (indirect method, male weights), without the level-dependent masking terms. SNR 30 dB per band [D] (60 dB(A) speech vs the WHO 30 dB(A) bedroom guideline).\n");
    m.push_str(&format!(
        "\nThe room node's speaker is placed as installed: centre ({:.3}, {:.4}, {:.4}) m, facing down (vigil_hw::room::speaker_pose). It is modelled as an omnidirectional source. A Ø40 mm driver is directional above about 2 kHz (ka ≈ 0.73 at 2 kHz, 1.5 at 4 kHz), so the direct sound into the room's upper bands is somewhat weaker off its axis than modelled.\n",
        speaker[0], speaker[1], speaker[2]
    ));
    let longer = (0..NB).filter(|&b| t30s[b] > sab[b]).count();
    if longer > 0 {
        m.push_str(&format!(
            "\nIn {longer} of {NB} bands the image-source T30 is longer than Sabine's estimate. The model has specular walls and no diffuse scattering, so with the absorption on the floor, ceiling and curtain, energy running between the hard walls decays slowly. Furniture and objects scatter in a real room, so its decay is shorter, which raises the STI. Leaving out the masking terms and modelling the speaker as omnidirectional can each put the modelled STI above the real one. The net direction is not known: these STI values are not a bound.\n"
        ));
    }
    std::fs::write(&md, m).unwrap();
    println!("wrote {out} and {md}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{Wall, WallConstruction};

    fn layout_json(west: Option<WallConstruction>) -> Value {
        let solid = Some(WallConstruction { material: P2040Material::Concrete, layers: 1, layer_thickness_m: 0.12 });
        let wall = |id: &str, construction| Wall { id: id.into(), a: [0.0, 0.0], b: [4.0, 0.0], thickness_m: 0.12, height_m: 2.4, construction };
        let l = Layout {
            name: "t".into(),
            ceiling_height_m: 2.4,
            rooms: Vec::new(),
            walls: vec![wall("apt-1/w-south", solid), wall("apt-1/w-bed-east", west)],
            openings: Vec::new(),
            furniture: Vec::new(),
            zones: Vec::new(),
        };
        serde_json::to_value(l).unwrap()
    }

    /// Each side absorbs as its wall's construction; a wall without one is
    /// refused by its id.
    #[test]
    fn walls_absorb_as_their_construction_and_a_wall_without_one_is_refused() {
        let stud = WallConstruction { material: P2040Material::Plasterboard, layers: 2, layer_thickness_m: 0.0125 };
        let l = checked_layout(&layout_json(Some(stud))).unwrap();
        assert_eq!(wall_absorber(&l, "apt-1/w-south"), "concreteWallPainted");
        assert_eq!(wall_absorber(&l, "apt-1/w-bed-east"), "plasterboardPartition");
        let err = checked_layout(&layout_json(None)).unwrap_err();
        assert!(err.contains("apt-1/w-bed-east states no construction") && !err.contains("w-south"), "{err}");
    }
}
