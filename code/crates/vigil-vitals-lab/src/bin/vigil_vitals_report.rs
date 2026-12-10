//! Write docs/results/radar_vitals.md from the three runs' outputs, so no
//! number in it is typed by hand.
//!
//!   vigil_vitals_report --coverage target-vitals/out/coverage/coverage.json \
//!     --validate target-vitals/out/validate/summary.json \
//!     --real target-vitals/out/real/real.json [--confirm confirm.json] \
//!     [--d29-a0 A0/summary.json --d29-a1 A1/summary.json] [--superseded OLD/real.json] \
//!     [--parralejo summary.json] [--leecho summary.json --leecho-nights nights.jsonl] \
//!     [--pause CHOICE SUMMARY --pause-first CHOICE SUMMARY] \
//!     --out ../docs/results/radar_vitals.md
//!   vigil_vitals_report --check
//!
//! --parralejo (tools/vitals/parralejo.py summary) and --leecho with
//! --leecho-nights (tools/vitals/leecho.py summary, and its extract's
//! nights.jsonl) add the pre-registered further datasets
//! (docs/results/vitals_real_preregistration.md Amendments 2 and 3).
//!
//! --pause and --pause-first (each run's pause_choice.json and
//! pause_summary.json, committed in docs/results as breathing_pause_choice.json,
//! breathing_pause_summary.json and their _first_ pair) add the breath-pause
//! selection (docs/results/breathing_pause_preregistration.md, read beside the
//! choice file) and its open items.
//!
//! real.json with `references` (vigil_breathing_real --references) gives the
//! real-people section against the pre-registered primary reference with the
//! earlier counted one beside it; --confirm adds the held-out test's outcome
//! (tools/vitals/real_rate_methods.py confirm).

use serde_json::Value;
use std::path::{Path, PathBuf};
use vigil_radar::acceptance::OUTSIDE_LOA_SHARE;
use vigil_radar::breathing::{CEILING_MIN_AMPLITUDE_CONTRAST, CEILING_RATE_METHOD, GATE_MAX_FAST_SHARE, GATE_MIN_MOTION_SNR_DB, GATE_MIN_QUALITY, VALIDATED_LOA_BPM};
use vigil_vitals_lab::bland_altman::Agreement;
use vigil_vitals_lab::gate::{score, validated_loa_bpm, Gate, MAE_TARGET_BPM};
use vigil_vitals_lab::night::EstimateRecord;
use vigil_vitals_lab::pause;
use vigil_vitals_lab::provenance::{sha256_file, InputFile, Provenance};

fn load(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

fn f(v: &Value, digits: usize) -> String {
    v.as_f64().map_or("n/a".into(), |x| format!("{x:.digits$}"))
}

fn signed(v: &Value, digits: usize) -> String {
    v.as_f64().map_or("n/a".into(), |x| format!("{x:+.digits$}"))
}

fn agreement_row(label: &str, a: &Value, extra: &str) -> String {
    format!(
        "| {label} | {} | {} | {} | {} to {} (±{}) | {} | {} |{extra}\n",
        a["n"],
        signed(&a["bias"], 2),
        f(&a["sd"], 2),
        signed(&a["loaLow"], 2),
        signed(&a["loaHigh"], 2),
        f(&a["loaCiHalf"], 2),
        f(&a["mae"], 2),
        f(&a["p95Abs"], 2)
    )
}

const SOURCES: &str = "\
## Sources of the model

[P] published value, [S] standard, [D] our decision, [M] to be measured.

| What | Value | Source |
|---|---|---|
| Awake resting rate band | 12–20 /min; each resident drawn inside it [D] | NEWS2, Royal College of Physicians 2017 [S] |
| Breath-to-breath CV, awake | rate 20.8 ± 11.5 %, tidal volume 33 ± 14.9 %, Ti/Ttot 17.9 ± 6.5 %; larger at 60–81 y | Tobin et al., J Appl Physiol 1988;65:309 (PMID 3403474) [P] |
| Variability by sleep stage | lower in deep sleep, higher in REM; factors [D] | Mador & Tobin, Am Rev Respir Dis 1991;144:481 (PMID 1892283) [P] |
| Ventilation in sleep | 7.66 l/min awake, 7.18 NREM, 6.46 REM; REM tidal volume 73 % | Douglas et al., Thorax 1982;37:840 (PMID 7164002) [P] |
| Apnoea–hypopnoea index, age ≥ 60 | median 21.1 /h (IQR 9.4–35.6) men, 10.8 /h (5.5–20.0) women, 14.3 /h (7.0–27.2) all | HypnoLaus, Heinzer et al., Lancet Respir Med 2015;3:310 (PMID 25682233) [P] |
| Event definitions | apnoea/hypopnoea ≥ 10 s, hypopnoea ≥ 30 % flow reduction | AASM scoring manual [S] |
| Sighs in sleep | 1.66 /h, 1–25 a night, ≥ 2× tidal volume, sometimes followed by a central apnoea | Perez-Padilla et al., Sleep 1983;6:234 (PMID 6622880) [P] |
| Position shifts, age 65–80 | 2.1 /h; prone rare, right side preferred | De Koninck et al., Sleep 1992;15:143 (PMID 1579788) [P] |
| Thoracic vs abdominal motion by posture | thoracic larger, abdominal smaller sitting | Kaneko & Horie, Respir Care 2012;57:1442 (PMID 22348414) [P direction] |
| Chest excursion, RCS, reflectivity, duvet loss, floor Γ² | swept over ranges | [M]: to be measured with belts and a reference target (docs/PLAN.md G4) |
| Nominal chest along the bed | (1 − 0.720)·1.70 m below the top of the head + 0.10 m pillow | Drillis & Contini via Winter, Biomechanics and Motor Control of Human Movement, Fig. 4.1 [P]; [D] |
| Agreement method | bias, SD, 95 % limits of agreement and their CI | Bland & Altman, Lancet 1986;1:307 (PMID 2868172) |
| Real radar dataset | 30 healthy adults, 24 GHz six-port CW radar at ~40 cm, Task Force Monitor reference | Schellenberger et al., Sci Data 2020;7:291 (PMID 32901032), figshare 10.6084/m9.figshare.12186516.v2, CC BY 4.0 |
";

/// The real-people section when real.json scores against the references of
/// docs/results/vitals_real_preregistration.md (vigil_breathing_real
/// `--references`), and the held-out test's outcome when given (`--confirm`,
/// tools/vitals/real_rate_methods.py `confirm`).
fn real_section(real: &Value, confirm: Option<&Value>) -> String {
    let refs = &real["references"];
    let rows = refs["rows"].as_array().cloned().unwrap_or_default();
    let primary = rows.first().cloned().unwrap_or(Value::Null);
    let mut md = format!("{}. Radar: {}.\n\n", real["dataset"].as_str().unwrap_or(""), real["radar"].as_str().unwrap_or(""));
    md.push_str(&format!(
        "Reference (primary, fixed on the development subjects before any held-out run; docs/results/vitals_real_preregistration.md): {}. Beside it, the other references on the same windows (tools/vitals/real_rate_methods.py), and the lab's earlier counted reference ({}).\n\n",
        primary["what"].as_str().unwrap_or(""),
        real["reference"].as_str().unwrap_or("")
    ));
    md.push_str("| Resting windows, against | n | bias | SD | 95 % LoA (CI) | MAE | p95 |\n|---|---|---|---|---|---|---|\n");
    for (k, r) in rows.iter().enumerate() {
        let name = r["key"].as_str().unwrap_or("");
        let tag = if k == 0 { format!("{name} (primary)") } else { name.to_string() };
        md.push_str(&agreement_row(&format!("{tag}, every estimate"), &r["all"], ""));
        if k == 0 {
            md.push_str(&agreement_row(&format!("{tag}, peak-quality gate"), &r["qualityGated"], ""));
        }
    }
    md.push_str(&agreement_row("the earlier counted reference, every estimate", &real["resting"]["all"], ""));
    md.push_str(&agreement_row("the earlier counted reference, peak-quality gate", &real["resting"]["qualityGated"], ""));
    let c = &refs["countedReference"];
    let over: Vec<String> = c["subjectsOver2"]
        .as_array()
        .map(|a| a.iter().map(|s| format!("{} {}", s["subject"].as_str().unwrap_or(""), signed(&s["meanExcess"], 2))).collect())
        .unwrap_or_default();
    // In those subjects, whether each other reference reads with the zero crossings (within 2 /min) or not.
    let others: Vec<String> = [("neurokitPeaks", "NeuroKit2's peaks"), ("monitorRate", "the monitor's own rate")]
        .iter()
        .filter_map(|(key, shown)| {
            let subs = c["subjectsOver2"].as_array()?;
            let have: Vec<(&str, &Value)> = subs.iter().filter_map(|s| s["others"][key].as_object().map(|_| (s["subject"].as_str().unwrap_or(""), &s["others"][key]["meanDiff"]))).collect();
            let off: Vec<String> = have.iter().filter(|(_, d)| d.as_f64().is_some_and(|d| d.abs() > 2.0)).map(|(s, d)| format!("{s} {}", signed(d, 2))).collect();
            let of = if have.len() == subs.len() { format!("{}", have.len()) } else { format!("the {} it has a value for", have.len()) };
            let not = if off.is_empty() { String::new() } else { format!(" (not in {})", off.join(", ")) };
            Some(format!("{shown} within 2 /min in {} of {of}{not}", have.len() - off.len()))
        })
        .collect();
    md.push_str(&format!(
        "\nThe earlier counted reference counts more breaths than the zero crossings (diagnosis: docs/results/vitals_real_preregistration.md section 3): in {} of {} subjects its mean is more than 2 /min above them ({}); in {} subjects the two are within 0.5 /min. In those {} subjects, the other references' means against the zero crossings: {}. The product's bias is {} /min against the counted reference and {} /min against the zero crossings.\n",
        over.len(),
        c["subjects"],
        over.join(", "),
        c["subjectsWithin0.5"],
        over.len(),
        others.join("; "),
        signed(&real["resting"]["all"]["bias"], 2),
        signed(&primary["all"]["bias"], 2)
    ));
    if let Some(cf) = confirm {
        let p = &cf["byReference"]["ref_zc"];
        let g = &cf["byReference"]["ref_tfm"];
        let pt = &p["point"];
        let v = &cf["verdict"];
        let yes = |b: &Value| if b.as_bool() == Some(true) { "holds" } else { "fails" };
        md.push_str(&format!(
            "\nHeld-out test (pre-registered; {} subjects, {} Resting windows, paired, against the zero crossings): the counting rate method ({}) against the product's spectral peak: MAE {} against {}, ΔMAE {} (95 % subject-bootstrap interval {} to {}); LoA width {} against {} (Δ {}); against the monitor's own rate ΔMAE {} ({} subjects). Rule 1 (ΔMAE below 0 with its interval) {}, rule 2 (LoA not wider) {}, rule 3 (monitor-rate guard ≤ +0.10) {}: the counting method is **{}** on real people.\n",
            p["subjects"],
            p["n"],
            cf["candidateCode"].as_str().unwrap_or(""),
            f(&pt["maeB"], 2),
            f(&pt["maeA"], 2),
            signed(&pt["dMae"], 2),
            signed(&p["ci95"]["dMae"][0], 2),
            signed(&p["ci95"]["dMae"][1], 2),
            f(&pt["widthB"], 2),
            f(&pt["widthA"], 2),
            signed(&pt["dWidth"], 2),
            signed(&g["point"]["dMae"], 2),
            g["subjects"],
            yes(&v["rule1_dMaeBelow0WithCi"]),
            yes(&v["rule2_widthNotLarger"]),
            yes(&v["rule3_guardWithin0.10"]),
            if v["supported"].as_bool() == Some(true) { "supported" } else { "not supported" }
        ));
        md.push_str(&format!(
            "\nPLAN G4 (MAE ≤ 1 /min), held out, against the zero crossings: counting, {}; spectral peak, {}.\n",
            g4(&pt["maeB"], &p["ci95"]["maeB"]),
            g4(&pt["maeA"], &p["ci95"]["maeA"])
        ));
        md.push_str("\nThe same held-out windows against every reference (each method agrees best with a reference of its own kind; rule 3 guards against that):\n\n| reference | subjects | windows | spectral peak MAE | counting MAE | ΔMAE (95 % CI) | LoA width, spectral → counting |\n|---|---|---|---|---|---|---|\n");
        for key in ["ref_zc", "ref_nkm", "ref_tfm", "ref_psd", "ref_prod"] {
            let r = &cf["byReference"][key];
            if !r.is_object() {
                continue;
            }
            md.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} ({} to {}) | {} → {} |\n",
                reference_name(key),
                r["subjects"],
                r["n"],
                f(&r["point"]["maeA"], 2),
                f(&r["point"]["maeB"], 2),
                signed(&r["point"]["dMae"], 2),
                signed(&r["ci95"]["dMae"][0], 2),
                signed(&r["ci95"]["dMae"][1], 2),
                f(&r["point"]["widthA"], 2),
                f(&r["point"]["widthB"], 2)
            ));
        }
    }
    md
}

/// PLAN G4 (MAE ≤ 1 /min) stated from a point MAE and its 95 % interval.
fn g4(point: &Value, ci: &Value) -> String {
    let (p, lo, hi) = (point.as_f64().unwrap_or(f64::NAN), ci[0].as_f64().unwrap_or(f64::NAN), ci[1].as_f64().unwrap_or(f64::NAN));
    let ci = format!("95 % CI {lo:.2}–{hi:.2}");
    if hi <= 1.0 {
        format!("met with confidence ({p:.2}; {ci})")
    } else if p <= 1.0 {
        format!("met on the point estimate ({p:.2}), not with confidence ({ci})")
    } else {
        format!("not met ({p:.2}; {ci})")
    }
}

fn reference_name(key: &str) -> &'static str {
    match key {
        "ref_zc" => "zero crossings (primary)",
        "ref_nkm" => "NeuroKit2 peaks",
        "ref_tfm" => "the monitor's own rate (the guard)",
        "ref_psd" => "the impedance's spectral peak",
        "ref_prod" => "the earlier counted reference",
        _ => "",
    }
}

const PARRALEJO_SOURCE: &str = "Parralejo F, Paredes JA, Álvarez FJ, Vicario Á, Sci Data 2026;13:897 (doi:10.1038/s41597-026-07172-9). Data: Zenodo record 18599983 v1.1, CC BY 4.0, used here with attribution; the paper is CC BY-NC-ND 4.0, so it is quoted, not adapted. TI IWR6843 60 GHz FMCW radar about 0.5 m in front of the chest at 10 frames/s; 110 participants aged 22–76 (30 aged 65 or more, 15 marked not healthy); four tests of 50–60 s each (lying and sitting, at rest with a breath hold of about 10 s, and after exercise); reference: a Movesense chest accelerometer. Pre-registered before any breathing number (docs/results/vitals_real_preregistration.md Amendment 2): the dataset authors' displacement (the complex profile averaged over the 8 virtual antennas, the strongest range bin, its phase), the product's rate stage on it at 10 Hz with both rate methods on the same windows, and as reference the zero crossings of the accelerometer's first principal component band-passed 0.05–0.5 Hz over each estimate's window. Intervals: subject-cluster bootstrap, 10 000 draws. This set adopts nothing.";

/// One row of an adapter's paired statistics (tools/vitals/real_rate_methods.py adapter_stats):
/// spectral peak (A) against counting (B) on the same windows.
fn adapter_row(labels: &[&str], st: &Value) -> String {
    let (p, ci, ga, gb) = (&st["point"], &st["ci95"], &st["agreementA"], &st["agreementB"]);
    // One participant: a participant-cluster bootstrap has no spread, so no interval is shown.
    let one = st["subjects"].as_u64().unwrap_or(0) < 2;
    let range = |c: &Value| if one { "no interval".to_string() } else { format!("{}–{}", f(&c[0], 2), f(&c[1], 2)) };
    let d_ci = if one { "no interval".to_string() } else { format!("{} to {}", signed(&ci["dMae"][0], 2), signed(&ci["dMae"][1], 2)) };
    format!(
        "| {} | {} | {} | {} ({}) | {} ({}) | {} ({}) | {} → {} | {} to {} | {} to {} | {} → {} |\n",
        labels.join(" | "),
        st["subjects"],
        st["n"],
        f(&p["maeA"], 2),
        range(&ci["maeA"]),
        f(&p["maeB"], 2),
        range(&ci["maeB"]),
        signed(&p["dMae"], 2),
        d_ci,
        signed(&p["biasA"], 2),
        signed(&p["biasB"], 2),
        signed(&ga["loaLow"], 2),
        signed(&ga["loaHigh"], 2),
        signed(&gb["loaLow"], 2),
        signed(&gb["loaHigh"], 2),
        f(&ga["p95Abs"], 2),
        f(&gb["p95Abs"], 2)
    )
}

const ADAPTER_HEAD: &str = "| subjects | windows | MAE spectral peak (95 % CI) | MAE counting (95 % CI) | ΔMAE counting − spectral (95 % CI) | bias spectral → counting | 95 % LoA spectral | 95 % LoA counting | p95 spectral → counting |";

/// The rate method a run's output records (vigil_breathing_real's real.json and
/// vigil_breathing_validate's summary.json record it since the product counts);
/// a run from before records none, and its method was the spectral peak.
fn method_name(run: &Value) -> &'static str {
    match run["rateMethod"].as_str() {
        Some("Count") => "counting",
        Some("CountAdv") => "extrema counting",
        Some("PsdPeak") | None => "the spectral peak",
        Some(_) => "an unrecorded method",
    }
}

fn short(commit: &Value) -> String {
    commit.as_str().map_or("unknown".into(), |c| c.chars().take(7).collect())
}

/// D-29's confirmation run (docs/results/ceiling_radar_config_preregistration.md section 5):
/// the same nights at A0 and at A1, paired, from the two runs' summary.json.
fn d29_section(a0: &Value, a1: &Value, counting: Option<&Value>) -> String {
    let mut md = String::from("## Ceiling radar configuration (D-29): the confirmation run\n\n");
    md.push_str(&format!(
        "Pre-registered (docs/results/ceiling_radar_config_preregistration.md section 5): the same {} validation and {} test nights ({} h asleep) at A0 (the breathing defaults at 1000 Hz, whose sweep overruns its period by Acconeer's timing model) and at A1 (650 Hz), with {}, paired on the same seeds; the report gate is chosen again on validation in each.\n\n",
        a1["nightsPerSplit"], a1["nightsPerSplit"], a1["asleepHours"], method_name(a1)
    ));
    md.push_str("| configuration | validation MAE | reported | gate chosen (SNR, quality, motion share) | test windows | bias | 95 % LoA (CI) | MAE |\n|---|---|---|---|---|---|---|---|\n");
    for (name, r) in [("A0 (1000 Hz)", a0), ("A1 (650 Hz)", a1)] {
        let (v, g, t) = (&r["validation"]["chosen"], &r["validation"]["chosen"]["gate"], &r["test"]["chosenGate"]["agreement"]);
        md.push_str(&format!(
            "| {name} | {} | {} % | {} dB, {}, {} | {} | {} | {} to {} (±{}) | {} |\n",
            f(&v["agreement"]["mae"], 3),
            f(&(v["shareReported"].as_f64().unwrap_or(f64::NAN) * 100.0).into(), 1),
            f(&g["minMotionSnrDb"], 0),
            f(&g["minQuality"], 0),
            f(&g["maxFastShare"], 2),
            t["n"],
            signed(&t["bias"], 2),
            signed(&t["loaLow"], 2),
            signed(&t["loaHigh"], 2),
            f(&t["loaCiHalf"], 2),
            f(&t["mae"], 3)
        ));
    }
    let num = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    let (t0, t1) = (&a0["test"]["chosenGate"]["agreement"], &a1["test"]["chosenGate"]["agreement"]);
    let ci = num(&t0["loaCiHalf"]) + num(&t1["loaCiHalf"]);
    let wider = num(&t1["loaHigh"]) - num(&t0["loaHigh"]) > ci || num(&t0["loaLow"]) - num(&t1["loaLow"]) > ci;
    let (v0, v1) = (num(&a0["validation"]["chosen"]["agreement"]["mae"]), num(&a1["validation"]["chosen"]["agreement"]["mae"]));
    let meets = |v: f64| if v <= 1.0 { "meets" } else { "misses" };
    let cost = (v1 > 1.0 && v0 <= 1.0) || wider;
    md.push_str(&format!(
        "\nThe rule: A1's validation {} PLAN G4's MAE ≤ 1.0 ({v1:.3}) where A0's {} it ({v0:.3}), and its test limits of agreement are {} A0's beyond the two intervals. {}\n\n",
        meets(v1),
        meets(v0),
        if wider { "wider than" } else { "not wider than" },
        if cost {
            "That is reported as the cost of running on the real sensor; the configuration still moves (A0 cannot run), and the claim carries A1's numbers."
        } else {
            "So no cost is reported under the pre-registered rule, and the claim carries A1's numbers."
        }
    ));
    // The per-content table, A0 against A1 (and A1 counting when the simulated nights ran it), by label.
    let rows = |r: &Value| -> Vec<(String, Value)> {
        r["test"]["byEvent"].as_array().map(|a| a.iter().map(|e| (e["label"].as_str().unwrap_or("").to_string(), e.clone())).collect()).unwrap_or_default()
    };
    let (r0, r1) = (rows(a0), rows(a1));
    let rc = counting.map(rows).unwrap_or_default();
    let gates: Vec<&Value> = [Some(a0), Some(a1), counting].into_iter().flatten().map(|r| &r["frozenGate"]).collect();
    let same_gate = gates.windows(2).all(|w| w[0] == w[1]);
    let gate = gates[0];
    md.push_str(&format!(
        "By what happened in the estimate's window (test split, {}{}):\n\n| window contains | A0 reported of produced | A0 MAE | A1 reported of produced | A1 MAE |{}\n|---|---|---|---|---|{}\n",
        if same_gate {
            format!("the gate {} froze: SNR ≥ {} dB, quality ≥ {}, motion share ≤ {}", if counting.is_some() { "all three runs" } else { "both runs" }, f(&gate["minMotionSnrDb"], 0), f(&gate["minQuality"], 0), f(&gate["maxFastShare"], 2))
        } else {
            "each run's frozen gate".to_string()
        },
        if counting.is_some() { "; the last two columns are the simulated nights above, at A1 with counting" } else { "" },
        if counting.is_some() { " A1 counting reported of produced | A1 counting MAE (bias) |" } else { "" },
        if counting.is_some() { "---|---|" } else { "" }
    ));
    let at = |r: &[(String, Value)], label: &str| r.iter().find(|(l, _)| l == label).map(|(_, e)| e.clone()).unwrap_or(Value::Null);
    for (label, e1) in &r1 {
        let e0 = at(&r0, label);
        md.push_str(&format!("| {label} | {} of {} | {} | {} of {} | {} |", e0["reported"], e0["produced"], f(&e0["agreement"]["mae"], 2), e1["reported"], e1["produced"], f(&e1["agreement"]["mae"], 2)));
        if counting.is_some() {
            let c = at(&rc, label);
            md.push_str(&format!(" {} of {} | {} ({}) |", c["reported"], c["produced"], f(&c["agreement"]["mae"], 2), signed(&c["agreement"]["bias"], 2)));
        }
        md.push('\n');
    }
    let (m0, m1) = (at(&r0, "movement"), at(&r1, "movement"));
    if !m1.is_null() {
        let up = num(&m1["agreement"]["mae"]) > num(&m0["agreement"]["mae"]);
        md.push_str(&format!(
            "\nMovement windows: MAE {} → {} ({} of {} and {} of {} reported). {} A1 spreads a frame's 16 sweeps over 25.1 ms instead of 17.0 ms, so fast chest motion smears the coherent mean more; at that number of windows the change is uncertain. \"No measurable cost\" holds for the pre-registered rule only.",
            f(&m0["agreement"]["mae"], 2),
            f(&m1["agreement"]["mae"], 2),
            m0["reported"],
            m0["produced"],
            m1["reported"],
            m1["produced"],
            if up { "This row moves the way section 4 predicted:" } else { "This row does not move the way section 4 predicted, though:" }
        ));
    }
    let oa = at(&r1, "obstructiveApnoea");
    if !oa.is_null() {
        md.push_str(&format!(
            " Obstructive apnoeas: at A1 the estimate reads {} /min against the breaths taken ({} windows reported, MAE {}): {} keeps reporting a normal rate through an apnoea, a product gap.",
            signed(&oa["agreement"]["bias"], 2),
            oa["reported"],
            f(&oa["agreement"]["mae"], 2),
            method_name(a1)
        ));
    }
    if counting.is_some() {
        md.push_str(&counting_against_spectral(&r1, &rc));
    }
    md.push_str("\n\n");
    md
}

/// What counting changes, window content by content, against the spectral peak on the same
/// A1 nights: where its MAE is lower, and its two weaknesses, named.
fn counting_against_spectral(spectral: &[(String, Value)], counting: &[(String, Value)]) -> String {
    let num = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    let at = |r: &[(String, Value)], label: &str| r.iter().find(|(l, _)| l == label).map(|(_, e)| e.clone()).unwrap_or(Value::Null);
    let (mut lower, mut higher) = (Vec::new(), Vec::new());
    for (label, s) in spectral {
        let c = at(counting, label);
        let (ms, mc) = (num(&s["agreement"]["mae"]), num(&c["agreement"]["mae"]));
        if !(ms.is_finite() && mc.is_finite()) {
            continue;
        }
        let named = format!("{label} {:.2} → {:.2}", ms, mc);
        if mc < ms {
            lower.push(named);
        } else if mc > ms {
            higher.push((label.clone(), named, c.clone()));
        }
    }
    let mut out = format!("\n\nCounting against the spectral peak on the same A1 nights, MAE by window content: lower in {}.", lower.join(", "));
    for (label, named, c) in &higher {
        let why = if label.contains("ypopnoea") {
            "counting misses shallow breaths that stay under its hysteresis (0.3 of the 75th percentile of the band-passed displacement)"
        } else {
            "the cause is not attributed"
        };
        out.push_str(&format!(" Higher in {named} (bias {}): {why}.", signed(&c["agreement"]["bias"], 2)));
    }
    let oa = at(counting, "obstructiveApnoea");
    if !oa.is_null() {
        out.push_str(&format!(
            " Through obstructive apnoeas counting still reports a near-normal rate (bias {}, MAE {}), so the product gap stands with either method.",
            signed(&oa["agreement"]["bias"], 2),
            f(&oa["agreement"]["mae"], 2)
        ));
    }
    out.push_str(" The counting method is not tuned here: any change to it is a new pre-registration.");
    out
}

/// What this page's results leave open. The head radar's item is read from the code at
/// report time: it stands while the head radar counts but its gate and limit were frozen
/// with the spectral peak. Ledger N-36's is read from the simulated nights' summary (`val`):
/// a run of the amended objective names it, open until phase C's day reports its check
/// (docs/results/breathing_gate_preregistration.md). The apnoea and hypopnoea items follow
/// the breath-pause selection (`pause`) when it froze extrema counting.
fn open_items(val: &Value, pause: Option<&PauseRuns>) -> String {
    use vigil_radar::breathing::{BreathingConfig, RateMethod, HEAD_VALIDATED_LOA_BPM};
    let mut items = Vec::new();
    if BreathingConfig::head_radar().rate_method == RateMethod::Count {
        items.push(format!(
            "The robot's head radar counts breaths, but its report gate and its validated limit (HEAD_VALIDATED_LOA_BPM, {HEAD_VALIDATED_LOA_BPM} /min) were frozen with the spectral peak (docs/results/head_radar_vitals.md): its own validation is run again before either is relied on."
        ));
    }
    if val["selection"].is_object() {
        items.push(if val["validation"]["chosen"].is_null() {
            "Ledger N-36: no candidate gate met both constraints of the amended objective (docs/results/breathing_gate_preregistration.md section 3), so no gate was chosen and the product's gate stays as frozen when the nights ran; N-36 stays open.".into()
        } else {
            "Ledger N-36: the ceiling gate was chosen by the amended objective (docs/results/breathing_gate_preregistration.md); the day regenerated under the frozen gate reports its acceptance check in phase C, and N-36 stays open until it has.".into()
        });
    }
    match pause.map(|p| &p.summary["test"]).filter(|t| t["chosen"]["candidate"]["rate"] == "CountAdv") {
        Some(t) => {
            let oa = t["chosen"]["events"].as_array().and_then(|e| e.iter().find(|e| e["kind"] == "obstructiveApnoea")).and_then(|e| e["meanShareWithheld"].as_f64()).unwrap_or(f64::NAN);
            items.push(format!("Obstructive apnoeas: the ceiling radar now withholds part of their windows ({:.0} % on average, the breath-pause section) and reports a rate through the rest; detecting the apnoea itself (an amplitude drop against a pre-event baseline, chest against abdomen) is not built.", 100.0 * oa));
            items.push("Hypopnoeas: zero-crossing counting misses shallow breaths that stay under its hysteresis (the D-29 section); the ceiling radar counts extrema since the breath-pause selection, and the robot's head radar still counts zero crossings.".into());
            items.push("Extrema counting has no real-data validation: the held-out real-data rule above validated zero-crossing counting.".into());
            if let (Some(r), Some(false)) = (t["rederivedLoaBpm"].as_f64(), t["rederivedAdopted"].as_bool()) {
                items.push(format!("VALIDATED_LOA_BPM: re-derived {r} under the frozen breath-pause candidate, not adopted; {VALIDATED_LOA_BPM} stays by ruling (the breath-pause section)."));
            }
        }
        None => {
            items.push("Obstructive apnoeas: the product keeps reporting a near-normal rate through them with either rate method (the tables above); detecting the apnoea itself (amplitude drop, chest against abdomen) is not built.".into());
            items.push("Hypopnoeas with counting: counting misses shallow breaths that stay under its hysteresis (the D-29 section); the method is not tuned here, and any change to it is a new pre-registration.".into());
        }
    }
    items.push("D-29 on hardware: on an XM125 at 650 Hz, Metadata.max_sweep_rate ≥ 650 Hz, high_speed_mode 1 and 20 Hz frames held (docs/results/ceiling_radar_config_preregistration.md section 6); no hardware yet.".into());
    items.push("Real people with the product's own sensor: the A121's pulsed front end, the 1.6 m ceiling geometry and duvets are not in any real dataset here.".into());
    let mut md = String::from("## Open items\n\n");
    for i in items {
        md.push_str(&format!("- {i}\n"));
    }
    md.push('\n');
    md
}

/// The breath-pause selection's result files (docs/results/breathing_pause_results.md):
/// each run's pause_choice.json and pause_summary.json, the first run's and the amended
/// run's, and the pre-registration beside the choice file (its Amendment 1 heading dates
/// the first result).
struct PauseRuns {
    first_choice: Value,
    first_summary: Value,
    choice: Value,
    summary: Value,
    preregistration_path: PathBuf,
    preregistration: String,
}

impl PauseRuns {
    fn load(choice: &Path, summary: &Path, first_choice: &Path, first_summary: &Path) -> PauseRuns {
        let c = load(choice);
        let name = c["setup"]["preregistration"].as_str().map(|p| Path::new(p).file_name().expect("a pre-registration file").to_os_string()).expect("the choice names its pre-registration");
        let pre = choice.with_file_name(name);
        let text = std::fs::read_to_string(&pre).unwrap_or_else(|e| panic!("{}: {e}", pre.display()));
        PauseRuns { first_choice: load(first_choice), first_summary: load(first_summary), choice: c, summary: load(summary), preregistration_path: pre, preregistration: text }
    }
}

/// The order the breath-pause section lists the truth events in: the pauses, then the
/// hypopnoeas, then the post-sigh pause.
const PAUSE_EVENT_ORDER: [&str; 5] = ["centralApnoea", "obstructiveApnoea", "centralHypopnoea", "obstructiveHypopnoea", "postSighPause"];

/// (d)'s event-free margin, in percentage points, as a run's objective states it
/// ("event-free windows reported >= K0's share - 2.0 percentage points").
fn pause_margin_points(run: &Value) -> f64 {
    let clause = "event-free windows reported >= K0's share - ";
    let o = run["choice"]["objective"].as_str().expect("the run's objective");
    let at = o.find(clause).expect("(d)'s event-free clause") + clause.len();
    o[at..].split(' ').next().and_then(|x| x.parse().ok()).expect("(d)'s margin")
}

/// `k` of `n` (two members of `v`), as a percentage.
fn pause_share(v: &Value, k: &str, n: &str) -> f64 {
    100.0 * v[k].as_f64().unwrap_or(f64::NAN) / v[n].as_f64().unwrap_or(f64::NAN)
}

/// A candidate by its rate method and tests ("CountAdv with the contrast test at 0.3").
fn pause_candidate_name(c: &Value) -> String {
    let tests: Vec<String> = [("contrast", &c["minContrast"]), ("autocorrelation", &c["minAcfPeak"])]
        .iter()
        .filter_map(|(name, v)| v.as_f64().map(|x| format!("the {name} test at {x}")))
        .collect();
    let rate = c["rate"].as_str().unwrap_or("an unrecorded rate method");
    if tests.is_empty() {
        rate.into()
    } else {
        format!("{rate} with {}", tests.join(" and "))
    }
}

/// The breath-pause selection (ledger N-56): the first result, Amendment 1, the outcome,
/// the test split scored once, VALIDATED_LOA_BPM's rule and what the frozen candidate costs.
fn pause_section(p: &PauseRuns) -> String {
    let (first, c, s) = (&p.first_choice["choice"], &p.choice["choice"], &p.summary["test"]);
    assert_eq!(p.first_summary["test"]["k0"], s["k0"], "both runs scored K0 on the same test split");
    let setup = &p.choice["setup"];
    let commit = |run: &Value| run["provenance"]["commit"].as_str().map_or("unknown".into(), |x| x.chars().take(8).collect::<String>());
    let date = p.preregistration.lines().find_map(|l| l.strip_prefix("## Amendment 1 (")).and_then(|l| l.split(',').next()).expect("the pre-registration's Amendment 1 heading");
    let flags = |v: &Value| ["a", "b", "c", "d", "e"].map(|k| v[k].as_bool() == Some(true));
    let mut md = String::from("## Breath pauses and shallow breaths (pre-registered selection, N-56)\n\n");
    let seeds = |k: &str| format!("{}–{}", setup[k][0], setup[k][1]);
    md.push_str(&format!(
        "The ceiling radar's rate method and a withholding test inside the window were chosen on whole nights by {}: {} validation nights (seeds {}) and {} test nights ({}), each {} h asleep, with the {} mm lens. There were {} candidates against the product as it was (K0: zero crossings counted, nothing withheld). The choice was mechanical on validation, and the test split was scored once, for the chosen candidate and K0. The record is docs/results/breathing_pause_results.md.\n\n",
        setup["preregistration"].as_str().unwrap_or("its pre-registration"),
        setup["nightsPerSplit"],
        seeds("validationSeeds"),
        setup["nightsPerSplit"],
        seeds("testSeeds"),
        setup["asleepHours"].as_f64().unwrap_or(f64::NAN),
        setup["antenna"]["lens"]["diameter_mm"],
        c["candidates"].as_array().map_or(0, |v| v.len())
    ));
    let (m_first, m) = (pause_margin_points(&p.first_choice), pause_margin_points(&p.choice));
    if first["chosen"].is_null() {
        let k0 = pause_share(&first["k0"], "eventFreeReported", "eventFreeProduced");
        let near: Vec<&Value> = first["candidates"].as_array().map_or(vec![], |v| v.iter().filter(|v| flags(v).iter().filter(|x| !**x).count() == 1).collect());
        let nearest = match near.as_slice() {
            [v] if v["d"].as_bool() == Some(false) => format!(
                " The nearest, {}, reported {:.2} % of the event-free windows, against the bound of {k0:.2} − {m_first:.1} = {:.2} %.",
                pause_candidate_name(&v["candidate"]),
                pause_share(v, "eventFreeReported", "eventFreeProduced"),
                k0 - m_first
            ),
            _ => String::new(),
        };
        md.push_str(&format!("- First result ({date}, at {}): no candidate met all five constraints.{nearest}\n", commit(&p.first_choice)));
    } else {
        md.push_str(&format!("- First result ({date}, at {}): {} was chosen.\n", commit(&p.first_choice), pause_candidate_name(&first["chosen"])));
    }
    md.push_str(&format!("- Amendment 1 (post-hoc, after that result): constraint (d)'s event-free bound went from {m_first:.1} to {m:.1} percentage points. No other bar changed, and there is no further amendment of the bars in this cycle.\n"));
    let chosen = &c["chosen"];
    let frozen = chosen["rate"].as_str() == Some(format!("{CEILING_RATE_METHOD:?}").as_str()) && chosen["minContrast"].as_f64() == Some(CEILING_MIN_AMPLITUDE_CONTRAST) && chosen["minAcfPeak"].is_null();
    if chosen.is_null() {
        md.push_str(&format!("- Outcome (at {}): no candidate met all five constraints, so nothing was chosen.\n\n", commit(&p.choice)));
        return md;
    }
    let meeting = c["candidates"].as_array().map_or(0, |v| v.iter().filter(|v| flags(v).iter().all(|x| *x)).count());
    let only = if meeting == 1 { "the only candidate to meet all five".to_string() } else { format!("one of {meeting} candidates to meet all five") };
    let rate = if chosen["rate"] == "CountAdv" { "It counts breaths from the window's extrema" } else { "It counts zero crossings" };
    let contrast = chosen["minContrast"].as_f64().map_or(String::new(), |x| format!(", and it withholds a window whose smallest quarter RMS is below {x} of its largest"));
    let acf = chosen["minAcfPeak"].as_f64().map_or("; the autocorrelation test is off".to_string(), |x| format!("; it withholds a window whose autocorrelation peak is below {x}"));
    let freeze = if frozen {
        "It is frozen in the product (vigil-radar CEILING_RATE_METHOD and CEILING_MIN_AMPLITUDE_CONTRAST; flag Pause)."
    } else {
        "It is not what this build's ceiling radar runs (vigil-radar CEILING_RATE_METHOD and CEILING_MIN_AMPLITUDE_CONTRAST)."
    };
    md.push_str(&format!("- Outcome (at {}): {} was chosen on validation, {only}. {rate}{contrast}{acf}. {freeze}\n\n", commit(&p.choice), chosen["rate"].as_str().unwrap_or("?")));
    let l = pause::SELECTION_LOA_BPM;
    md.push_str(&format!("| test split, scored once | reported of produced | bias | SD | 95 % LoA (CI) | MAE | p95 | asleep outside {l} /min |\n|---|---|---|---|---|---|---|---|\n"));
    let (k0, ch) = (&s["k0"], &s["chosen"]);
    for (label, t) in [("K0, the product before", k0), (if frozen { "frozen" } else { "chosen" }, ch)] {
        let a = &t["agreement"];
        md.push_str(&format!(
            "| {label} | {} of {} | {} | {} | {} to {} (±{}) | {} | {} | {} of {} ({:.1} %), P = {} |\n",
            t["reported"],
            t["produced"],
            signed(&a["bias"], 2),
            f(&a["sd"], 2),
            signed(&a["loaLow"], 2),
            signed(&a["loaHigh"], 2),
            f(&a["loaCiHalf"], 2),
            f(&a["mae"], 3),
            f(&a["p95Abs"], 2),
            t["asleep"]["outside"],
            t["asleep"]["n"],
            pause_share(&t["asleep"], "outside", "n"),
            p_text(&t["asleep"]["pValue"])
        ));
    }
    let met = if s["meetsTestBar"].as_bool() == Some(true) { "is met" } else { "is missed: a finding" };
    md.push_str(&format!("\nThe test bar (P ≥ {} at {l} /min on the asleep test estimates, and MAE ≤ {MAE_TARGET_BPM:.1}) {met}.\n\n", pause::threshold()));
    if let Some(r) = s["rederivedLoaBpm"].as_f64() {
        let a = &ch["agreement"];
        let larger = a["loaLow"].as_f64().unwrap_or(f64::NAN).abs().max(a["loaHigh"].as_f64().unwrap_or(f64::NAN).abs());
        let k0a = &k0["agreement"];
        let k0_rule = validated_loa_bpm(&Agreement { loa_low: k0a["loaLow"].as_f64().unwrap_or(f64::NAN), loa_high: k0a["loaHigh"].as_f64().unwrap_or(f64::NAN), ..Agreement::default() });
        let in_force = VALIDATED_LOA_BPM;
        md.push_str(&format!("VALIDATED_LOA_BPM re-derives by its rule to {r} on the frozen candidate's test estimates (the larger limit, {larger:.3}, rounded up). "));
        if s["rederivedAdopted"].as_bool() == Some(true) {
            md.push_str(&format!("That is at most {in_force}, so it is adopted: the day check judges at it from then on."));
        } else {
            md.push_str(&format!(
                "That is above {in_force}, so it is not adopted, and {in_force} stays by ruling. Both facts hold on the split. {in_force} bounds the errors empirically: {:.1} % of the asleep test estimates are beyond it, inside the day check's {:.0} % test. The parametric limits are wider because the errors' tails are heavy (p95 {} /min).",
                pause_share(&ch["asleep"], "outside", "n"),
                100.0 * OUTSIDE_LOA_SHARE,
                f(&a["p95Abs"], 2)
            ));
        }
        md.push_str(&format!(" On the same split, K0's limits re-derive to {k0_rule}.\n\n"));
    }
    md.push_str("The costs, on the test split against K0:\n");
    let (cov0, cov1) = (100.0 * k0["timeCoverage"].as_f64().unwrap_or(f64::NAN), 100.0 * ch["timeCoverage"].as_f64().unwrap_or(f64::NAN));
    md.push_str(&format!("- The time covered by a reported estimate {} from {cov0:.1} % to {cov1:.1} %.\n", if cov1 < cov0 { "falls" } else { "rises" }));
    let (w0, w1) = (k0["withheldPerEventFreeSleepH"].as_f64().unwrap_or(0.0), ch["withheldPerEventFreeSleepH"].as_f64().unwrap_or(0.0));
    let before = if w0 == 0.0 { "none before".to_string() } else { format!("{w0:.1} before") };
    md.push_str(&format!("- {w1:.1} event-free windows are withheld per hour of event-free sleep ({before}).\n"));
    let high = ch["agreement"]["bias"].as_f64().is_some_and(|b| b > 0.0);
    md.push_str(&format!(
        "- The bias goes from {} to {} /min: the product now reads slightly {} on average.\n",
        signed(&k0["agreement"]["bias"], 2),
        signed(&ch["agreement"]["bias"], 2),
        if high { "high" } else { "low" }
    ));
    md.push_str(&format!("- Real pauses are not all withheld. Per truth event of at least {} s, the mean share of its windows withheld is:\n", pause::EVENT_MIN_S));
    let events = ch["events"].as_array().cloned().unwrap_or_default();
    let listed: Vec<&Value> = PAUSE_EVENT_ORDER.iter().filter_map(|k| events.iter().find(|e| e["kind"] == *k)).collect();
    for (i, e) in listed.iter().enumerate() {
        let n = if i == 0 { format!("{} events", e["events"]) } else { e["events"].to_string() };
        let end = if i + 1 == listed.len() { "." } else { ";" };
        md.push_str(&format!("  - {} {:.0} % ({n}){end}\n", e["kind"].as_str().unwrap_or("?"), 100.0 * e["meanShareWithheld"].as_f64().unwrap_or(f64::NAN)));
    }
    md.push_str("\n  The rest of those windows are still reported.\n\n");
    md.push_str("A withheld window reports no rate, with flag Pause; no care event is raised (the pre-registration's section 8).\n\n");
    md
}

/// Which configuration and rate method the simulated nights ran, from their summary.
fn sim_config_line(val: &Value) -> String {
    let commit = short(&val["provenance"]["commit"]);
    match val["sweepRateHz"].as_f64() {
        Some(hz) => format!("These nights ran the product's rate method, {}, with the ceiling radar sweeping at {} Hz (commit {commit}, from their provenance).\n\n", method_name(val), f(&hz.into(), 0)),
        None => format!(
            "These nights were made at commit {commit} (their provenance), before the run recorded its configuration: the ceiling radar at the earlier 1000 Hz sweep rate (A0) and {}. They predate the 650 Hz configuration (A1, D-29) and the counting rate method; the next update of this page replaces them with nights at A1 and counting.\n\n",
            method_name(val)
        ),
    }
}

/// The figures this page used to quote, from the earlier run's real.json, and why they changed.
fn superseded_line(real: &Value, old: &Value) -> String {
    format!(
        // A blank line first: the real-people section ends in a table, and a text line right after a table renders as one more row.
        "\nSuperseded: at commit {} the product's rate came from {}, and against the counted reference it read bias {} and MAE {} /min; those figures were quoted until the product adopted counting under the held-out rules above. This page's figures are the product's at its commit, which takes its rate from {}.\n",
        short(&old["provenance"]["commit"]),
        method_name(old),
        signed(&old["resting"]["all"]["bias"], 2),
        f(&old["resting"]["all"]["mae"], 2),
        method_name(real)
    )
}

/// The estimates whose quality is not finite (an adapter summary's qualityNotFinite:
/// [recording, t, label]), named, and how they are scored; empty when there are none.
fn not_finite(list: &Value, unit: &str) -> String {
    let items: Vec<String> = list.as_array().map(|a| a.iter().map(|x| format!("{} at {} {unit}", x[0].as_str().unwrap_or(""), f(&x[1], 0))).collect()).unwrap_or_default();
    if items.is_empty() {
        return String::new();
    }
    format!(
        "{} estimates have a quality that is not finite ({}): their displacement has NaN samples from the recording, and they are scored as the product at this code treats them, whose gate passes a NaN quality. ",
        items.len(),
        items.join(", ")
    )
}

/// What the rows' ΔMAE intervals say, from the rows (label, stats): where
/// counting's MAE is lower (interval below 0), where higher (above 0), and
/// how many rows' intervals contain 0. A row with one participant has no
/// interval (a participant-cluster bootstrap of one cluster has no spread)
/// and is named apart.
fn delta_statement(rows: &[(String, &Value)]) -> String {
    let (mut below, mut above, mut contain, mut single) = (Vec::new(), Vec::new(), 0usize, Vec::new());
    for (label, st) in rows {
        if st["subjects"].as_u64().unwrap_or(0) < 2 {
            single.push(label.clone());
            continue;
        }
        let c = &st["ci95"]["dMae"];
        let (lo, hi) = (c[0].as_f64().unwrap_or(f64::NAN), c[1].as_f64().unwrap_or(f64::NAN));
        let named = format!("{label} ({})", signed(&st["point"]["dMae"], 2));
        if hi < 0.0 {
            below.push(named);
        } else if lo > 0.0 {
            above.push(named);
        } else {
            contain += 1;
        }
    }
    let rows_word = |n: usize| if n == 1 { "row".to_string() } else { "rows".to_string() };
    let mut s = if below.is_empty() && above.is_empty() {
        "Counting and the spectral peak do not differ in any row: every ΔMAE interval contains 0. ".to_string()
    } else {
        let mut parts = Vec::new();
        if !below.is_empty() {
            parts.push(format!("counting's MAE is lower, the ΔMAE interval below 0, in {} {}: {}", below.len(), rows_word(below.len()), below.join("; ")));
        }
        if !above.is_empty() {
            parts.push(format!("counting's MAE is higher, the interval above 0, in {} {}: {}", above.len(), rows_word(above.len()), above.join("; ")));
        }
        parts.push(if contain == 0 { "the interval contains 0 in no row".to_string() } else { format!("the interval contains 0 in {contain} {}", rows_word(contain)) });
        let mut t = parts.join("; and ");
        t[..1].make_ascii_uppercase();
        t + ". "
    };
    if !single.is_empty() {
        let mut t = format!("{} {} a single participant and no interval. ", single.join(", "), if single.len() == 1 { "has" } else { "have" });
        t[..1].make_ascii_uppercase();
        s.push_str(&t);
    }
    s
}

const LEECHO_SOURCE: &str = "Lee Y, Cho SH, Kim S, Cho SH. Synchronized overnight polysomnography and IR-UWB radar dataset for sleep apnea-hypopnea analysis. Science Data Bank 2026, doi:10.57760/sciencedb.010gz, CC BY 4.0, used here with attribution (no associated paper found). 60 overnight recordings of 60 participants aged 20–81 (8 aged 65 or more), all with AHI ≥ 12.7; a Novelda X4M02 impulse radar at 10 frames/s, its mounting and distance not documented; the polysomnograph's abdominal effort (ABD), its breathing-rate trend (BR), sleep stages and apnea/hypopnea codes at 10 Hz (no thoracic channel). Pre-registered before any breathing number (docs/results/vitals_real_preregistration.md Amendment 3): each radar frame made analytic along fast time over the bins the dataset authors analyse; the night in 300 s segments, each tracking the bin with the largest slow-time variance over its first 60 s; its phase to displacement with the carrier read from the data and the X4's sampling rate, 23.328 GS/s (Novelda, X4 datasheet Rev A, 12 Feb 2023, Table 1.3); the product's rate stage at 10 Hz, starting afresh in each segment, with both rate methods on the same windows; as reference the zero crossings of ABD band-passed 0.05–0.5 Hz over each window. Scored: windows with no apnea or hypopnea code; those with one are reported apart. Intervals: participant-cluster bootstrap, 10 000 draws. This set adopts nothing.";

/// The Lee et al. 2026 section, from tools/vitals/leecho.py summary's summary.json and its
/// extract's nights.jsonl (docs/results/vitals_real_preregistration.md Amendment 3).
fn leecho_section(s: &Value, nights: &[Value]) -> String {
    let mut md = format!("### Lee et al. 2026: impulse radar over a polysomnography night, 60 apnoeic sleepers aged 20–81\n\n{LEECHO_SOURCE}\n\n| windows | reference {}\n|---|---|{}\n", ADAPTER_HEAD, "---|".repeat(9));
    let groups: Vec<(&String, &Value)> = s["scored"].as_object().map(|o| o.iter().collect()).unwrap_or_default();
    let order = |g: &str| ["all", "stage wake", "stage N1", "stage N2", "stage N3", "stage REM", "age < 65", "age >= 65"].iter().position(|x| *x == g).unwrap_or(99);
    let mut groups = groups;
    groups.sort_by_key(|(g, _)| (order(g), g.to_string()));
    let mut rows = Vec::new();
    for (g, by) in &groups {
        let st = &by["ref_abd_zc"];
        if st["n"].as_u64().unwrap_or(0) < 2 {
            continue;
        }
        md.push_str(&adapter_row(&[g, "ABD zero crossings"], st));
        rows.push((g.to_string(), st));
    }
    for ev in ["hypopnea", "apnea"] {
        let e = &s["events"][ev];
        if e["ref_abd_zc"]["n"].as_u64().unwrap_or(0) >= 2 {
            md.push_str(&adapter_row(&[&format!("{ev} windows (apart)"), "ABD zero crossings"], &e["ref_abd_zc"]));
        }
    }
    md.push('\n');
    let all = &s["scored"]["all"]["ref_abd_zc"];
    md.push_str(&format!(
        "{} nights, {} excluded; {} windows, {} with no apnea or hypopnea code (scored; {} of them with a constant ABD, which gives no reference). ",
        s["nights"],
        s["excluded"].as_array().map_or(0, |a| a.len()),
        s["windows"],
        s["byEvent"]["none"],
        s["abdConstantWindows"]
    ));
    md.push_str(&delta_statement(&rows));
    md.push_str(&format!("Over all scored windows: MAE {} (spectral peak) and {} (counting) /min, bias {} and {}. ", f(&all["point"]["maeA"], 2), f(&all["point"]["maeB"], 2), signed(&all["point"]["biasA"], 2), signed(&all["point"]["biasB"], 2)));
    for ev in ["hypopnea", "apnea"] {
        let e = &s["events"][ev];
        md.push_str(&format!(
            "During {ev} windows ({}) the peak-quality gate refuses {} % of the estimates; the rest report a rate. ",
            e["windows"],
            f(&(e["refusedShare"].as_f64().unwrap_or(f64::NAN) * 100.0).into(), 1)
        ));
    }
    md.push_str(&not_finite(&s["qualityNotFinite"], "s"));
    let br = &s["brDistribution"];
    let in_range = br["p1"].as_f64().is_some_and(|x| x >= 6.0) && br["p99"].as_f64().is_some_and(|x| x <= 60.0);
    let br_all = &s["scored"]["all"]["ref_br"];
    if in_range && br_all["n"].as_u64().unwrap_or(0) >= 2 {
        md.push_str(&format!(
            "The polysomnograph's BR trend (its units are not documented) lies in a breathing range over the scored windows (1st–99th percentile {}–{} /min, median {}), so it is reported beside ABD: MAE {} (spectral peak) and {} (counting), ΔMAE {} ({} to {}). ",
            f(&br["p1"], 1), f(&br["p99"], 1), f(&br["median"], 1),
            f(&br_all["point"]["maeA"], 2), f(&br_all["point"]["maeB"], 2), signed(&br_all["point"]["dMae"], 2), signed(&br_all["ci95"]["dMae"][0], 2), signed(&br_all["ci95"]["dMae"][1], 2)
        ));
    } else {
        md.push_str(&format!("The polysomnograph's BR trend does not lie in a breathing range over the scored windows (1st–99th percentile {}–{} /min), so it is not used as a reference. ", f(&br["p1"], 1), f(&br["p99"], 1)));
    }
    let dt: Vec<f64> = nights.iter().filter_map(|n| n["frameIntervalMeanS"].as_f64()).collect();
    let fc: Vec<f64> = nights.iter().filter_map(|n| n["carrierHz"].as_f64()).collect();
    let range = |v: &[f64]| (v.iter().cloned().fold(f64::INFINITY, f64::min), v.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
    let ((dt_lo, dt_hi), (fc_lo, fc_hi)) = (range(&dt), range(&fc));
    // At the nominal 10 Hz a night whose frames come every dt s reads its rates dt / 0.1 times the true ones.
    md.push_str(&format!(
        "The rate stage runs at the nominal 10 Hz as pre-registered; the frames' own mean interval is {:.4}–{:.4} s by night, which scales a night's rates by {:+.1} % to {:+.1} %. The carrier read from the data is {:.2}–{:.2} GHz by night (the X4's nominal 7.29 GHz).\n\n",
        dt_lo, dt_hi, (dt_lo / 0.1 - 1.0) * 100.0, (dt_hi / 0.1 - 1.0) * 100.0, fc_lo / 1e9, fc_hi / 1e9
    ));
    md
}

/// The Parralejo et al. 2026 section, from tools/vitals/parralejo.py summary's summary.json
/// (docs/results/vitals_real_preregistration.md Amendment 2).
fn parralejo_section(s: &Value) -> String {
    const TESTS: [&str; 4] = ["Lying/Rest", "Sitting/Rest", "Sitting/Post-exercise", "Lying/Post-exercise"];
    const GROUPS: [&str; 5] = ["all", "age < 65", "age >= 65", "healthy", "not healthy"];
    let at = |test: &str, group: &str| &s["byTest"][test][group]["ref_acc_zc"];
    let mut md = format!("### Parralejo et al. 2026: 60 GHz radar, 110 adults aged 22–76, awake\n\n{PARRALEJO_SOURCE}\n\n| test | group {}\n|---|---|{}\n", ADAPTER_HEAD, "---|".repeat(9));
    let mut rows = Vec::new();
    for test in TESTS {
        for group in GROUPS {
            let st = at(test, group);
            if st["n"].as_u64().unwrap_or(0) < 2 {
                continue;
            }
            md.push_str(&adapter_row(&[test, group], st));
            rows.push((format!("{test}, {group}"), st));
        }
    }
    md.push('\n');
    md.push_str(&delta_statement(&rows));
    let primary = at("Lying/Rest", "all");
    md.push_str(&format!(
        "The pre-registered primary row, Lying/Rest, has {} windows from {} subjects: the rest tests' windows that overlap the marked breath hold ({} of the set's {}) are not rate-scored, so the primary row is underpowered. ",
        primary["n"], primary["subjects"], s["holdWindows"], s["windows"]
    ));
    let (sit, lie) = (at("Sitting/Post-exercise", "all"), at("Lying/Post-exercise", "all"));
    let loa = |st: &Value, k: &str| format!("{} to {}", signed(&st[k]["loaLow"], 2), signed(&st[k]["loaHigh"], 2));
    md.push_str(&format!(
        "After exercise both methods miss by a wide margin: MAE {} (spectral peak) and {} (counting) /min sitting, {} and {} lying, with 95 % limits of agreement {} and {} sitting and {} and {} lying. That is a limit of the product's rate stage after exertion. ",
        f(&sit["point"]["maeA"], 2), f(&sit["point"]["maeB"], 2), f(&lie["point"]["maeA"], 2), f(&lie["point"]["maeB"], 2),
        loa(sit, "agreementA"), loa(sit, "agreementB"), loa(lie, "agreementA"), loa(lie, "agreementB")
    ));
    md.push_str("The reference's band (0.05–0.5 Hz, the method frozen in Amendment 2) cuts off above 30 /min, and breathing after exercise can be faster, so the reference may read low there; that is a limit of the frozen method, and changing it needs a new amendment and fresh data. ");
    md.push_str(&format!(
        "{} of the {} hold windows are refused by the peak-quality gate (quality below {}); the hold (about 10 s) fills only part of a 20 s window, so this does not test the gate. ",
        s["holdRefused"]["product"], s["holdWindows"], f(&s["minQuality"], 1)
    ));
    md.push_str(&not_finite(&s["qualityNotFinite"], "s"));
    md.truncate(md.trim_end().len());
    md.push_str("\n\n");
    md
}

/// A summary's gate (null fields as the grid's open values).
fn gate_of(g: &Value) -> Gate {
    Gate {
        min_motion_snr_db: g["minMotionSnrDb"].as_f64().unwrap_or(f64::NEG_INFINITY),
        min_quality: g["minQuality"].as_f64().unwrap_or(0.0),
        max_fast_share: g["maxFastShare"].as_f64().unwrap_or(1.0),
    }
}

/// A P value as it reads: four decimals, or two significant digits when smaller.
fn p_text(p: &Value) -> String {
    match p.as_f64() {
        Some(x) if x >= 1e-4 => format!("{x:.4}"),
        Some(x) => format!("{x:.1e}"),
        None => "not computed".into(),
    }
}

/// The simulated nights from vigil_breathing_validate's summary and its test
/// records: a run of the gate objective fixed before the first run, or (its
/// summary has `selection`) of the objective amended for ledger N-36
/// (docs/results/breathing_gate_preregistration.md), whose validation may
/// have chosen no gate.
fn sim_section(val: &Value, recs: &[EstimateRecord]) -> String {
    let mut md = String::from("## Simulated nights (test split)\n\n");
    md.push_str(&sim_config_line(val));
    if val["selection"].is_object() {
        md.push_str(&amended_sim_section(val, recs));
    } else {
        md.push_str(&fixed_sim_section(val, recs));
    }
    md
}

/// The section for a run of the objective fixed before the first run.
fn fixed_sim_section(val: &Value, recs: &[EstimateRecord]) -> String {
    let mut md = String::new();
    let t = &val["test"];
    let chosen = &val["validation"]["chosen"]["gate"];
    let gate = gate_of(chosen);
    let frozen = Gate { min_motion_snr_db: GATE_MIN_MOTION_SNR_DB, min_quality: GATE_MIN_QUALITY, max_fast_share: GATE_MAX_FAST_SHARE };
    md.push_str(&format!(
        "{} validation and {} test nights (each 10–40 min awake in bed, then {} h asleep). Gate objective, fixed before the run: {}.\n\n- Chosen on validation: modulation SNR ≥ {} dB, peak quality ≥ {}, motion share ≤ {} (validation MAE {} /min, {} % reported).\n- Frozen in the product (vigil-radar GATE_*, read at report time): the same values: **{}**.\n\n",
        val["nightsPerSplit"],
        val["nightsPerSplit"],
        val["asleepHours"],
        val["objective"].as_str().unwrap_or(""),
        f(&chosen["minMotionSnrDb"], 0),
        f(&chosen["minQuality"], 0),
        f(&chosen["maxFastShare"], 2),
        f(&val["validation"]["chosen"]["agreement"]["mae"], 2),
        f(&(val["validation"]["chosen"]["shareReported"].as_f64().unwrap_or(0.0) * 100.0).into(), 1),
        frozen == gate
    ));
    md.push_str("| test split | n | bias | SD | 95 % LoA (CI) | MAE | p95 |\n|---|---|---|---|---|---|---|\n");
    md.push_str(&agreement_row("every estimate (no gate)", &t["noGate"]["agreement"], ""));
    md.push_str(&agreement_row("the product's gate", &t["chosenGate"]["agreement"], ""));
    // A run whose own frozen gate was not validation's choice (the product was frozen again after
    // it, to that choice): that gate's row, for comparison, never as the product's.
    if val["frozenMatchesValidationChoice"] == Value::Bool(false) && frozen == gate {
        md.push_str(&agreement_row(&format!("previous product gate (motion share ≤ {}), for comparison", f(&val["frozenGate"]["maxFastShare"], 2)), &t["frozenGate"]["agreement"], ""));
    }
    let in_bed: f64 = t["nights"].as_array().map_or(0.0, |n| n.iter().filter_map(|x| x["inBedS"].as_f64()).sum());
    let reported = t["chosenGate"]["reported"].as_f64().unwrap_or(0.0);
    md.push_str(&format!(
        "\nWith the gate the product reports {} % of its estimates, a reading every 10 s over {} % of the time in bed. PLAN G4's target (MAE ≤ 1 /min) is met on validation and {} on test.\n\n",
        f(&(t["chosenGate"]["shareReported"].as_f64().unwrap_or(0.0) * 100.0).into(), 1),
        f(&(reported * 10.0 / in_bed.max(1.0) * 100.0).into(), 0),
        if t["chosenGate"]["agreement"]["mae"].as_f64().unwrap_or(f64::INFINITY) <= 1.0 { "also met" } else { "missed" }
    ));
    md.push_str(&events_table(recs, gate));
    md
}

/// The section for a run of the amended objective: what section 5 of the
/// pre-registration reports in any case. With no gate chosen the product's
/// gate is the one frozen when the nights ran, and the tables are at it.
fn amended_sim_section(val: &Value, recs: &[EstimateRecord]) -> String {
    let mut md = String::new();
    let (t, v) = (&val["test"], &val["validation"]);
    let frozen = Gate { min_motion_snr_db: GATE_MIN_MOTION_SNR_DB, min_quality: GATE_MIN_QUALITY, max_fast_share: GATE_MAX_FAST_SHARE };
    let run_frozen = gate_of(&val["frozenGate"]);
    let chosen = (!v["chosen"].is_null()).then(|| gate_of(&v["chosen"]["gate"]));
    let l = f(&val["selection"]["objective"]["loaBpm"], 1);
    let candidate = |c: &Value| {
        format!(
            "modulation SNR ≥ {} dB, peak quality ≥ {}, motion share ≤ {} (validation MAE {} /min, {} % reported; {} of {} outside {l} /min, P = {})",
            f(&c["gate"]["minMotionSnrDb"], 0),
            f(&c["gate"]["minQuality"], 0),
            f(&c["gate"]["maxFastShare"], 2),
            f(&c["agreement"]["mae"], 2),
            f(&(c["shareReported"].as_f64().unwrap_or(0.0) * 100.0).into(), 1),
            c["outside"],
            c["reported"],
            p_text(&c["pValue"])
        )
    };
    md.push_str(&format!(
        "{} validation and {} test nights (each 10–40 min awake in bed, then {} h asleep). Gate objective: {}.\n\n",
        val["nightsPerSplit"],
        val["nightsPerSplit"],
        val["asleepHours"],
        val["objective"].as_str().unwrap_or("")
    ));
    match chosen {
        Some(_) => md.push_str(&format!("- Chosen on validation: {}; P ≥ {} is needed.\n", candidate(&v["chosen"]), f(&val["selection"]["threshold"], 3))),
        None => md.push_str("- Chosen on validation: none. No candidate gate met both constraints, so this run chose no gate and the product's gate stays as frozen when the nights ran (docs/results/breathing_gate_preregistration.md section 3).\n"),
    }
    if v["maeOnly"].is_null() {
        md.push_str("- Constraint (a) alone would choose: none (no candidate met the MAE target).\n");
    } else {
        md.push_str(&format!("- Constraint (a) alone would choose: {}.\n", candidate(&v["maeOnly"])));
    }
    md.push_str(&format!(
        "- Frozen in the product (vigil-radar GATE_*, read at report time): modulation SNR ≥ {} dB, peak quality ≥ {}, motion share ≤ {}; the same as the validation choice: **{}**.\n",
        f(&GATE_MIN_MOTION_SNR_DB.into(), 0),
        f(&GATE_MIN_QUALITY.into(), 0),
        f(&GATE_MAX_FAST_SHARE.into(), 2),
        chosen == Some(frozen)
    ));
    if !val["validatedLoaBpm"]["rederived"].is_null() {
        md.push_str(&format!(
            "- VALIDATED_LOA_BPM by its rule on the test split at the chosen gate (the larger magnitude of its 95 % limits of agreement, rounded up to 0.1 /min): {}; in force at report time: {VALIDATED_LOA_BPM}.\n",
            f(&val["validatedLoaBpm"]["rederived"], 1)
        ));
    }
    md.push_str("\n| test split | n | bias | SD | 95 % LoA (CI) | MAE | p95 |\n|---|---|---|---|---|---|---|\n");
    md.push_str(&agreement_row("every estimate (no gate)", &t["noGate"]["agreement"], ""));
    let (product, product_gate) = match chosen {
        Some(g) if g == frozen => {
            md.push_str(&agreement_row("the product's gate", &t["chosenGate"]["agreement"], ""));
            if run_frozen != g {
                md.push_str(&agreement_row(&format!("previous product gate (motion share ≤ {}), for comparison", f(&val["frozenGate"]["maxFastShare"], 2)), &t["frozenGate"]["agreement"], ""));
            }
            (&t["chosenGate"], g)
        }
        Some(_) => {
            md.push_str(&agreement_row("chosen on validation, not frozen in the product", &t["chosenGate"]["agreement"], ""));
            md.push_str(&agreement_row("the product's gate (frozen when the nights ran)", &t["frozenGate"]["agreement"], ""));
            (&t["frozenGate"], run_frozen)
        }
        None => {
            md.push_str(&agreement_row("the product's gate (none chosen; frozen when the nights ran)", &t["frozenGate"]["agreement"], ""));
            (&t["frozenGate"], run_frozen)
        }
    };
    if chosen.is_some() {
        md.push_str(&format!("\nAt the chosen gate the test split has {} of {} estimates outside {l} /min, P = {}.\n", t["chosenGate"]["outside"], t["chosenGate"]["reported"], p_text(&t["chosenGate"]["pValue"])));
    }
    let in_bed: f64 = t["nights"].as_array().map_or(0.0, |n| n.iter().filter_map(|x| x["inBedS"].as_f64()).sum());
    let reported = product["reported"].as_f64().unwrap_or(0.0);
    let on_test = if product["agreement"]["mae"].as_f64().unwrap_or(f64::INFINITY) <= 1.0 { "met" } else { "missed" };
    md.push_str(&format!(
        "\nWith the gate the product reports {} % of its estimates, a reading every 10 s over {} % of the time in bed. PLAN G4's target (MAE ≤ 1 /min) is {}.\n\n",
        f(&(product["shareReported"].as_f64().unwrap_or(0.0) * 100.0).into(), 1),
        f(&(reported * 10.0 / in_bed.max(1.0) * 100.0).into(), 0),
        if chosen.is_some() { format!("met on validation and {on_test} on test") } else { format!("{on_test} on test at the product's gate") }
    ));
    md.push_str(&events_table(recs, product_gate));
    md
}

/// The test split by what happened in each estimate's window, at the product's gate.
fn events_table(recs: &[EstimateRecord], gate: Gate) -> String {
    let mut md = String::from("By what happened in the estimate's window (test split, the product's gate):\n\n| window contains | produced | reported | MAE of the reported |\n|---|---|---|---|\n");
    let mut kinds: Vec<String> = recs.iter().flat_map(|r| r.events.clone()).collect();
    kinds.sort();
    kinds.dedup();
    kinds.insert(0, "nothing".into());
    for k in &kinds {
        let sel: Vec<EstimateRecord> = recs.iter().filter(|r| if k == "nothing" { r.events.is_empty() } else { r.events.contains(k) }).cloned().collect();
        let s = score(&sel, gate);
        md.push_str(&format!("| {k} | {} | {} | {} |\n", s.produced, s.reported, f(&s.agreement.mae.into(), 2)));
    }
    md.push_str("\nKnown failure: during an obstructive apnoea the chest keeps moving against the closed airway, so the radar sees periodic motion while no air flows; most of those windows pass the gate and report a rate. Detecting apnoeas themselves (amplitude drop, chest/abdomen phase) is not built.\n\n");
    md
}

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    let arg = |k: &str| v.iter().position(|a| a == k).map(|i| PathBuf::from(&v[i + 1]));
    if v.iter().any(|a| a == "--check") {
        assert!(SOURCES.contains("PMID 25682233"));
        assert_eq!(signed(&serde_json::json!(1.234), 2), "+1.23");
        assert_eq!(f(&Value::Null, 2), "n/a");
        let a = |bias: f64, mae: f64| serde_json::json!({ "n": 100, "bias": bias, "sd": 1.0, "loaLow": bias - 1.96, "loaHigh": bias + 1.96, "loaCiHalf": 0.3, "mae": mae, "p95Abs": 2.0 });
        let real = serde_json::json!({
            "dataset": "D", "radar": "R", "reference": "the counted one",
            "resting": { "all": a(-1.91, 2.49), "qualityGated": a(-1.90, 2.48) },
            "references": { "primary": "zeroCrossings", "rows": [
                { "key": "zeroCrossings", "what": "zero crossings", "all": a(0.01, 1.4), "qualityGated": a(0.0, 1.39) },
                { "key": "monitorRate", "what": "monitor", "all": a(-1.4, 2.3), "qualityGated": a(-1.4, 2.3) } ],
                "countedReference": { "subjects": 30, "subjectsOver2": [
                    { "subject": "GDN0003", "windows": 50, "meanExcess": 5.98, "others": { "neurokitPeaks": { "windows": 50, "meanDiff": -0.07 }, "monitorRate": null } },
                    { "subject": "GDN0030", "windows": 40, "meanExcess": 6.69, "others": { "neurokitPeaks": { "windows": 40, "meanDiff": 1.14 }, "monitorRate": { "windows": 40, "meanDiff": 11.8 } } } ],
                    "subjectsWithin0.5": 20 } },
        });
        let confirm = serde_json::json!({ "candidateCode": "Count @ x", "verdict": { "rule1_dMaeBelow0WithCi": true, "rule2_widthNotLarger": false, "rule3_guardWithin0.10": true, "supported": false },
            "byReference": { "ref_zc": { "n": 800, "subjects": 15, "point": { "maeA": 1.04, "maeB": 0.88, "dMae": -0.2, "widthA": 11.0, "widthB": 11.5, "dWidth": 0.5 }, "ci95": { "dMae": [-0.4, -0.05], "maeA": [0.70, 1.42], "maeB": [0.58, 1.24] } },
                             "ref_psd": { "n": 800, "subjects": 15, "point": { "maeA": 0.76, "maeB": 1.09, "dMae": 0.33, "widthA": 11.0, "widthB": 10.0 }, "ci95": { "dMae": [0.14, 0.53] } },
                             "ref_tfm": { "subjects": 12, "point": { "dMae": 0.02 } } } });
        let s = real_section(&real, Some(&confirm));
        assert!(s.contains("| zeroCrossings (primary), every estimate | 100 | +0.01 |"), "{s}");
        assert!(s.contains("| the earlier counted reference, every estimate | 100 | -1.91 |") && s.contains("in 2 of 30 subjects its mean is more than 2 /min above them (GDN0003 +5.98, GDN0030 +6.69)"), "{s}");
        assert!(s.contains("In those 2 subjects, the other references' means against the zero crossings: NeuroKit2's peaks within 2 /min in 2 of 2; the monitor's own rate within 2 /min in 0 of the 1 it has a value for (not in GDN0030 +11.80)."), "{s}");
        assert!(s.contains("The product's bias is -1.91 /min against the counted reference and +0.01 /min against the zero crossings."), "{s}");
        assert!(s.contains("rule 2 (LoA not wider) fails") && s.contains("**not supported**"), "{s}");
        assert!(s.contains("counting, met on the point estimate (0.88), not with confidence (95 % CI 0.58–1.24)"), "{s}");
        assert!(s.contains("spectral peak, not met (1.04; 95 % CI 0.70–1.42)"), "{s}");
        assert!(s.contains("| the impedance's spectral peak | 15 | 800 | 0.76 | 1.09 | +0.33 (+0.14 to +0.53) | 11.00 → 10.00 |"), "{s}");
        // The Parralejo section from its summary.json: rows, the intervals, the primary row's size, the limits.
        let st = |n: u64, subj: u64, a: f64, b: f64, lo: f64, hi: f64| {
            let g = |m: f64| serde_json::json!({ "n": n, "bias": 0.1, "sd": 1.0, "loaLow": -16.5, "loaHigh": 10.43, "mae": m, "p95Abs": 15.85 });
            serde_json::json!({ "n": n, "subjects": subj, "point": { "maeA": a, "maeB": b, "dMae": b - a, "biasA": -3.04, "biasB": -2.09 },
                "ci95": { "maeA": [a - 0.5, a + 0.5], "maeB": [b - 0.5, b + 0.5], "dMae": [lo, hi] }, "agreementA": g(a), "agreementB": g(b) })
        };
        let by = |x: Value| serde_json::json!({ "all": { "ref_acc_zc": x, "ref_acc_nk": { "n": 0 } } });
        let pj = serde_json::json!({ "windows": 1405, "holdWindows": 659, "holdRefused": { "product": 7 }, "minQuality": 2.0, "qualityNotFinite": [], "byTest": {
            "Lying/Rest": by(st(20, 18, 1.61, 2.15, -0.67, 2.19)), "Sitting/Rest": by(st(25, 23, 4.38, 3.26, -2.82, 0.41)),
            "Sitting/Post-exercise": by(st(348, 109, 5.06, 5.03, -0.56, 0.50)), "Lying/Post-exercise": by(st(351, 110, 5.30, 5.28, -0.72, 0.68)) } });
        let p = parralejo_section(&pj);
        assert!(p.contains("| Lying/Rest | all | 18 | 20 | 1.61 (1.11–2.11) | 2.15 (1.65–2.65) | +0.54 (-0.67 to +2.19) | -3.04 → -2.09 | -16.50 to +10.43 | -16.50 to +10.43 | 15.85 → 15.85 |"), "{p}");
        assert!(p.contains("every ΔMAE interval contains 0") && p.contains("Lying/Rest, has 20 windows from 18 subjects") && p.contains("(659 of the set's 1405)"), "{p}");
        assert!(p.contains("MAE 5.06 (spectral peak) and 5.03 (counting) /min sitting, 5.30 and 5.28 lying") && p.contains("7 of the 659 hold windows are refused"), "{p}");
        assert!(p.contains("CC BY 4.0, used here with attribution") && p.contains("CC BY-NC-ND 4.0, so it is quoted, not adapted") && !p.contains("not finite") && p.contains("does not test the gate.\n\n"), "{p}");
        let mut pj2 = pj.clone();
        pj2["byTest"]["Sitting/Rest"]["all"]["ref_acc_zc"]["ci95"]["dMae"] = serde_json::json!([-2.82, -0.10]);
        assert!(parralejo_section(&pj2).contains("Counting's MAE is lower, the ΔMAE interval below 0, in 1 row: Sitting/Rest, all (-1.12); and the interval contains 0 in 3 rows."), "{}", parralejo_section(&pj2));
        // The Lee et al. section from its summary.json and nights.jsonl: scored rows in order, events apart, BR only in a breathing range.
        let lc = serde_json::json!({ "nights": 60, "excluded": [], "windows": 141872, "byEvent": { "none": 77963, "hypopnea": 46450, "apnea": 17459 }, "abdConstantWindows": 639,
            "brDistribution": { "n": 70000, "p1": 9.5, "median": 15.6, "p99": 26.0 }, "minQuality": 2.0, "qualityNotFinite": [["912_d230308", 14975.0, "none"], ["912_d230315", 15285.0, "hypopnea"]],
            "scored": { "stage N2": { "ref_abd_zc": st(42075, 60, 2.0, 1.8, -0.4, 0.1), "ref_br": { "n": 0 } }, "severity Mild": { "ref_abd_zc": st(1907, 1, 1.19, 1.10, -0.08, -0.08), "ref_br": { "n": 0 } }, "all": { "ref_abd_zc": st(77324, 60, 2.2, 2.0, -0.30, -0.10), "ref_br": st(70000, 60, 2.5, 2.4, -0.2, 0.1) } },
            "events": { "hypopnea": { "windows": 46450, "refusedShare": 0.12, "ref_abd_zc": st(40000, 60, 3.0, 3.1, -0.1, 0.3), "ref_br": { "n": 0 } },
                        "apnea": { "windows": 17459, "refusedShare": 0.31, "ref_abd_zc": { "n": 0 }, "ref_br": { "n": 0 } } } });
        let nights = vec![serde_json::json!({ "frameIntervalMeanS": 0.0996, "carrierHz": 6.82e9 }), serde_json::json!({ "frameIntervalMeanS": 0.1022, "carrierHz": 7.67e9 })];
        let l = leecho_section(&lc, &nights);
        let (i_all, i_n2) = (l.find("| all | ABD zero crossings | 60 | 77324 |").expect(&l), l.find("| stage N2 | ABD zero crossings | 60 | 42075 |").expect(&l));
        assert!(i_all < i_n2 && l.contains("| hypopnea windows (apart) | ABD zero crossings | 60 | 40000 |") && !l.contains("| apnea windows (apart)"), "{l}");
        assert!(l.contains("Counting's MAE is lower, the ΔMAE interval below 0, in 1 row: all (-0.20); and the interval contains 0 in 1 row. Severity Mild has a single participant and no interval.") && l.contains("| severity Mild | ABD zero crossings | 1 | 1907 | 1.19 (no interval) | 1.10 (no interval) | -0.09 (no interval) |") && l.contains("60 nights, 0 excluded; 141872 windows, 77963 with no apnea or hypopnea code"), "{l}");
        assert!(l.contains("2 estimates have a quality that is not finite (912_d230308 at 14975 s, 912_d230315 at 15285 s)") && l.contains("During apnea windows (17459) the peak-quality gate refuses 31.0 %") && l.contains("lies in a breathing range over the scored windows (1st–99th percentile 9.5–26.0 /min"), "{l}");
        assert!(l.contains("0.0996–0.1022 s by night, which scales a night's rates by -0.4 % to +2.2 %") && l.contains("6.82–7.67 GHz"), "{l}");
        let mut lc2 = lc.clone();
        lc2["brDistribution"]["p99"] = serde_json::json!(240.0);
        assert!(leecho_section(&lc2, &nights).contains("does not lie in a breathing range"), "BR out of range is not used");
        // Which configuration the simulated nights ran, recorded or (an older run) not; the superseded figures.
        let old_val = serde_json::json!({ "provenance": { "commit": "80d4eab17da8827ba1dadeb1888d6f2c90c85f9d" } });
        let new_val = serde_json::json!({ "provenance": { "commit": "abcdef0123" }, "rateMethod": "Count", "sweepRateHz": 650.0 });
        assert!(sim_config_line(&old_val).contains("made at commit 80d4eab") && sim_config_line(&old_val).contains("1000 Hz sweep rate (A0) and the spectral peak"), "{}", sim_config_line(&old_val));
        assert!(sim_config_line(&new_val).contains("counting, with the ceiling radar sweeping at 650 Hz (commit abcdef0"), "{}", sim_config_line(&new_val));
        let old_real = serde_json::json!({ "provenance": { "commit": "24642eee26e6" }, "resting": { "all": a(-1.9128, 2.4928) } });
        let sl = superseded_line(&serde_json::json!({ "rateMethod": "Count" }), &old_real);
        assert!(sl.contains("at commit 24642ee the product's rate came from the spectral peak") && sl.contains("bias -1.91 and MAE 2.49 /min") && sl.starts_with("\nSuperseded: ") && sl.ends_with("takes its rate from counting.\n"), "{sl}");
        // D-29's paired run: both rows, the rule's outcome either way, the per-content table, movement and apnoea.
        let run = |vmae: f64, lo: f64, hi: f64, mov: f64, mov_n: u64| {
            let ev = |label: &str, produced: u64, reported: u64, mae: f64, bias: f64| serde_json::json!({ "label": label, "produced": produced, "reported": reported, "agreement": { "mae": mae, "bias": bias } });
            serde_json::json!({ "nightsPerSplit": 16, "asleepHours": 1.5,
                "validation": { "chosen": { "agreement": { "mae": vmae }, "shareReported": 0.97, "gate": { "minMotionSnrDb": 15.0, "minQuality": 2.0, "maxFastShare": 0.0 } } },
                "test": { "chosenGate": { "agreement": { "n": 9550, "bias": 0.0, "loaLow": lo, "loaHigh": hi, "loaCiHalf": 0.07, "mae": 1.045 } },
                          "byEvent": [ev("none", 8891, 8558, 0.84, -0.12), ev("movement", 204, mov_n, mov, -1.56), ev("obstructiveApnoea", 310, 235, 7.15, 6.86)] } })
        };
        let (d0, d1) = (run(0.993, -4.08, 4.09, 2.95, 20), run(0.990, -4.05, 4.06, 3.61, 22));
        let d = d29_section(&d0, &d1, None);
        assert!(d.contains("| A1 (650 Hz) | 0.990 | 97.0 % | 15 dB, 2, 0.00 | 9550 | +0.00 | -4.05 to +4.06 (±0.07) | 1.045 |"), "{d}");
        assert!(d.contains("A1's validation meets PLAN G4's MAE ≤ 1.0 (0.990) where A0's meets it (0.993), and its test limits of agreement are not wider than A0's") && d.contains("So no cost is reported"), "{d}");
        assert!(d.contains("| movement | 20 of 204 | 2.95 | 22 of 204 | 3.61 |") && d.contains("Movement windows: MAE 2.95 → 3.61 (20 of 204 and 22 of 204 reported). This row moves the way section 4 predicted"), "{d}");
        assert!(d.contains("reads +6.86 /min against the breaths taken (235 windows reported, MAE 7.15): the spectral peak keeps reporting a normal rate through an apnoea, a product gap."), "{d}");
        // With the counting nights as a third column: the same gate named once, counting's gains and its weaknesses.
        let ev = |label: &str, mae: f64, bias: f64| (label.to_string(), serde_json::json!({ "label": label, "produced": 100, "reported": 90, "agreement": { "mae": mae, "bias": bias } }));
        let spec = vec![ev("none", 0.84, -0.12), ev("obstructiveHypopnoea", 1.31, -0.74), ev("obstructiveApnoea", 7.15, 6.86), ev("sigh", 1.52, -0.70)];
        let cnt = vec![ev("none", 0.48, -0.23), ev("obstructiveHypopnoea", 2.02, -1.84), ev("obstructiveApnoea", 6.11, 5.80), ev("sigh", 1.04, -0.78)];
        let cs = counting_against_spectral(&spec, &cnt);
        assert!(cs.contains("lower in none 0.84 → 0.48, obstructiveApnoea 7.15 → 6.11, sigh 1.52 → 1.04."), "{cs}");
        assert!(cs.contains("Higher in obstructiveHypopnoea 1.31 → 2.02 (bias -1.84): counting misses shallow breaths that stay under its hysteresis"), "{cs}");
        assert!(cs.contains("counting still reports a near-normal rate (bias +5.80, MAE 6.11)") && cs.contains("any change to it is a new pre-registration"), "{cs}");
        let g = serde_json::json!({ "minMotionSnrDb": 15.0, "minQuality": 2.0, "maxFastShare": 0.0 });
        let (mut c0, mut c1) = (d0.clone(), d1.clone());
        c0["frozenGate"] = g.clone();
        c1["frozenGate"] = g.clone();
        let mut cn = run(0.873, -4.0, 3.55, 3.34, 22);
        cn["frozenGate"] = g;
        cn["rateMethod"] = "Count".into();
        let dc = d29_section(&c0, &c1, Some(&cn));
        assert!(dc.contains("(test split, the gate all three runs froze: SNR ≥ 15 dB, quality ≥ 2, motion share ≤ 0.00; the last two columns are the simulated nights above, at A1 with counting)"), "{dc}");
        assert!(dc.contains("| movement | 20 of 204 | 2.95 | 22 of 204 | 3.61 | 22 of 204 | 3.34 (-1.56) |") && dc.contains("Counting against the spectral peak on the same A1 nights"), "{dc}");
        let worse = d29_section(&d0, &run(1.02, -4.40, 4.50, 2.90, 22), None);
        assert!(worse.contains("misses PLAN G4's MAE ≤ 1.0 (1.020)") && worse.contains("are wider than A0's") && worse.contains("reported as the cost") && worse.contains("does not move the way section 4 predicted"), "{worse}");
        // The open list: the head radar item stands while the head radar counts with a gate frozen for the spectral peak.
        let oi = open_items(&cn, None);
        assert!(oi.starts_with("## Open items\n\n- The robot's head radar counts breaths") && oi.contains("D-29 on hardware") && oi.contains("Obstructive apnoeas"), "{oi}");
        assert!(!oi.contains("N-36"), "a run of the objective fixed before the first run names no N-36: {oi}");
        // The simulated nights from both forms of vigil_breathing_validate's summary. The
        // product's gate is read at report time, so the summaries are built around it.
        let frozen_now = serde_json::json!({ "minMotionSnrDb": GATE_MIN_MOTION_SNR_DB, "minQuality": GATE_MIN_QUALITY, "maxFastShare": GATE_MAX_FAST_SHARE });
        let other_gate = serde_json::json!({ "minMotionSnrDb": 20.0, "minQuality": 5.0, "maxFastShare": 0.0 });
        let scored = |gate: &Value, reported: u64, mae: f64| {
            serde_json::json!({ "gate": gate, "produced": 1000, "reported": reported, "shareReported": reported as f64 / 1000.0,
                "agreement": { "n": reported, "bias": -0.2, "sd": 1.9, "loaLow": -3.9, "loaHigh": 3.5, "loaCiHalf": 0.07, "mae": mae, "p95Abs": 3.9 } })
        };
        let candidate = |gate: &Value, reported: u64, outside: u64, p: f64| {
            let mut c = scored(gate, reported, 0.8);
            c["outside"] = outside.into();
            c["pValue"] = p.into();
            c
        };
        let summary = |selection: bool, chosen: Value, test_chosen: Value, run_frozen: &Value, rederived: Value| {
            let mut s = serde_json::json!({ "provenance": { "commit": "abcdef0123" }, "rateMethod": "Count", "sweepRateHz": 650.0, "nightsPerSplit": 16, "asleepHours": 1.5,
                "objective": "OBJ", "validation": { "chosen": chosen }, "frozenGate": run_frozen, "frozenMatchesValidationChoice": false,
                "test": { "noGate": scored(&Value::Null, 1000, 0.9), "frozenGate": scored(run_frozen, 950, 0.7), "chosenGate": test_chosen, "nights": [{ "inBedS": 5000.0 }] } });
            if selection {
                s["selection"] = serde_json::json!({ "objective": { "loaBpm": 4.0 }, "threshold": 0.025 });
                s["validation"]["maeOnly"] = candidate(&other_gate, 999, 77, 3e-9);
                s["validatedLoaBpm"] = serde_json::json!({ "inForce": VALIDATED_LOA_BPM, "rederived": rederived });
            }
            s
        };
        let old_frozen = serde_json::json!({ "minMotionSnrDb": 15.0, "minQuality": 2.0, "maxFastShare": 0.0 });
        let fixed = summary(false, scored(&frozen_now, 990, 0.873), scored(&frozen_now, 960, 0.8), &old_frozen, Value::Null);
        let s = sim_section(&fixed, &[]);
        let want = format!(
            "Gate objective, fixed before the run: OBJ.\n\n- Chosen on validation: modulation SNR ≥ {} dB, peak quality ≥ {}, motion share ≤ {} (validation MAE 0.87 /min, 99.0 % reported).\n- Frozen in the product (vigil-radar GATE_*, read at report time): the same values: **true**.\n\n",
            f(&frozen_now["minMotionSnrDb"], 0),
            f(&frozen_now["minQuality"], 0),
            f(&frozen_now["maxFastShare"], 2)
        );
        assert!(s.starts_with("## Simulated nights (test split)\n\n") && s.contains(&want) && s.contains("| the product's gate | 960 |") && s.contains("previous product gate (motion share ≤ 0.00), for comparison") && s.contains("is met on validation and also met on test."), "{s}");
        // Amended, the product frozen to validation's choice.
        let chosen = summary(true, candidate(&frozen_now, 990, 30, 0.31), candidate(&frozen_now, 960, 40, 0.07), &frozen_now, 4.0.into());
        let s = sim_section(&chosen, &[]);
        assert!(s.contains("Gate objective: OBJ.") && s.contains("(validation MAE 0.80 /min, 99.0 % reported; 30 of 990 outside 4.0 /min, P = 0.3100); P ≥ 0.025 is needed.") && s.contains("- Constraint (a) alone would choose: modulation SNR ≥ 20 dB, peak quality ≥ 5, motion share ≤ 0.00 (validation MAE 0.80 /min, 99.9 % reported; 77 of 999 outside 4.0 /min, P = 3.0e-9)."), "{s}");
        assert!(s.contains("the same as the validation choice: **true**") && s.contains("| the product's gate | 960 |") && !s.contains("for comparison") && s.contains("rounded up to 0.1 /min): 4.0; in force at report time") && s.contains("At the chosen gate the test split has 40 of 960 estimates outside 4.0 /min, P = 0.0700.") && s.contains("is met on validation and met on test."), "{s}");
        assert!(open_items(&chosen, None).contains("Ledger N-36: the ceiling gate was chosen by the amended objective") && open_items(&chosen, None).starts_with("## Open items\n\n- The robot's head radar"));
        // Amended, validation's choice not (yet) frozen in the product.
        let unfrozen = summary(true, candidate(&other_gate, 900, 10, 0.9), candidate(&other_gate, 880, 12, 0.8), &frozen_now, 3.8.into());
        let s = sim_section(&unfrozen, &[]);
        assert!(s.contains("**false**") && s.contains("| chosen on validation, not frozen in the product | 880 |") && s.contains("| the product's gate (frozen when the nights ran) | 950 |"), "{s}");
        // Amended, no gate chosen: the frozen gate stays, and nothing is said of a choice on test.
        let none = summary(true, Value::Null, Value::Null, &frozen_now, Value::Null);
        let s = sim_section(&none, &[]);
        assert!(s.contains("- Chosen on validation: none. No candidate gate met both constraints") && s.contains("| the product's gate (none chosen; frozen when the nights ran) | 950 |") && s.contains("is met on test at the product's gate."), "{s}");
        assert!(!s.contains("VALIDATED_LOA_BPM by its rule") && !s.contains("At the chosen gate") && s.contains("**false**"), "{s}");
        assert!(open_items(&none, None).contains("Ledger N-36: no candidate gate met both constraints"));
        println!("check: OK");
        return;
    }
    let (cov_p, val_p, real_p) = (arg("--coverage").expect("--coverage"), arg("--validate").expect("--validate"), arg("--real").expect("--real"));
    let out = arg("--out").expect("--out");
    let (cov, val, real) = (load(&cov_p), load(&val_p), load(&real_p));
    let confirm_p = arg("--confirm");
    let confirm = confirm_p.as_ref().map(|p| load(p));
    let (d29_a0_p, d29_a1_p) = (arg("--d29-a0"), arg("--d29-a1"));
    assert_eq!(d29_a0_p.is_some(), d29_a1_p.is_some(), "--d29-a0 goes with --d29-a1");
    let d29 = d29_a0_p.as_ref().zip(d29_a1_p.as_ref()).map(|(a, b)| (load(a), load(b)));
    let superseded_p = arg("--superseded");
    let superseded = superseded_p.as_ref().map(|p| load(p));
    let parralejo_p = arg("--parralejo");
    let parralejo = parralejo_p.as_ref().map(|p| load(p));
    let (leecho_p, leecho_nights_p) = (arg("--leecho"), arg("--leecho-nights"));
    assert_eq!(leecho_p.is_some(), leecho_nights_p.is_some(), "--leecho summary.json goes with --leecho-nights nights.jsonl");
    let leecho = leecho_p.as_ref().zip(leecho_nights_p.as_ref()).map(|(s, n)| {
        let nights: Vec<Value> = std::fs::read_to_string(n).unwrap_or_else(|e| panic!("{}: {e}", n.display())).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        (load(s), nights)
    });
    // --pause CHOICE SUMMARY and --pause-first CHOICE SUMMARY: two paths each.
    let arg2 = |k: &str| v.iter().position(|a| a == k).map(|i| (PathBuf::from(&v[i + 1]), PathBuf::from(&v[i + 2])));
    let (pause_p, pause_first_p) = (arg2("--pause"), arg2("--pause-first"));
    assert_eq!(pause_p.is_some(), pause_first_p.is_some(), "--pause goes with --pause-first");
    let pause_runs = pause_p.as_ref().zip(pause_first_p.as_ref()).map(|((c, s), (fc, fs))| PauseRuns::load(c, s, fc, fs));
    let pause_inputs: Vec<&PathBuf> = match (&pause_p, &pause_first_p, &pause_runs) {
        (Some((c, s)), Some((fc, fs)), Some(p)) => vec![fc, fs, c, s, &p.preregistration_path],
        _ => vec![],
    };
    let inputs = [Some(&cov_p), Some(&val_p), d29_a0_p.as_ref(), d29_a1_p.as_ref(), Some(&real_p), confirm_p.as_ref(), superseded_p.as_ref(), parralejo_p.as_ref(), leecho_p.as_ref(), leecho_nights_p.as_ref()]
        .into_iter()
        .flatten()
        .chain(pause_inputs)
        .map(|p| InputFile { path: p.display().to_string(), sha256: sha256_file(p).unwrap() })
        .collect();
    let prov = Provenance::here("vigil-vitals-lab vigil_vitals_report", inputs);
    let mut md = String::from("# Breathing radar: physiology, placement and accuracy\n\n");
    md.push_str(&format!(
        "Generated by `{}` at commit {}{} from the files below; every number comes from them.\n\n",
        prov.command,
        prov.commit.clone().unwrap_or_else(|| "unknown".into()),
        prov.build_diff.as_ref().map(|d| format!(" plus uncommitted changes (git object {d} of the diff)")).unwrap_or_default()
    ));
    for i in &prov.inputs {
        md.push_str(&format!("- `{}` sha256 `{}`\n", i.path, i.sha256));
    }
    md.push_str("\n## Placement: a ceiling unit above the bed, and its antenna\n\n");
    md.push_str("The radar is commissioned above the bed from the bed alone (vigil_sim::radar_mount): from the corner room node the chest would be about 4 m away at about 65° from vertical, and the A121's SPI link does not span that run. The antenna was chosen over lying positions drawn from the published shift and position data (objective fixed in advance: the highest 5th-percentile chest SNR).\n\n| antenna | HPBW | median chest SNR | 5th percentile | below 5 dB |\n|---|---|---|---|---|\n");
    for r in cov["rows"].as_array().unwrap() {
        md.push_str(&format!(
            "| {} | {}° | {} dB | {} dB | {} % |\n",
            r["label"].as_str().unwrap_or(""),
            f(&r["hpbwDeg"], 1),
            f(&r["medianDb"], 1),
            f(&r["p5Db"], 1),
            f(&(r["shareBelow5Db"].as_f64().unwrap_or(0.0) * 100.0).into(), 0)
        ));
    }
    let chosen_label = cov["rows"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["antenna"] == cov["chosen"]))
        .and_then(|r| r["label"].as_str())
        .unwrap_or("n/a");
    md.push_str(&format!("\nChosen: **{chosen_label}** ({} lying positions; chest SNR from the radar equation, simulator truth).\n\n", cov["draws"]));
    let recs_path = val_p.parent().unwrap().join("records_test.jsonl");
    let recs: Vec<EstimateRecord> = std::fs::read_to_string(&recs_path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    md.push_str(&sim_section(&val, &recs));
    if let Some((a0, a1)) = &d29 {
        // The simulated nights above, when they ran A1 with counting, give the third column.
        let counting = (method_name(&val) == "counting" && val["sweepRateHz"].as_f64() == Some(650.0)).then_some(&val);
        md.push_str(&d29_section(a0, a1, counting));
    }
    if let Some(p) = &pause_runs {
        md.push_str(&pause_section(p));
    }
    md.push_str("## Real people (public clinical dataset)\n\n");
    if real["references"].is_object() {
        md.push_str(&real_section(&real, confirm.as_ref()));
        if let Some(old) = &superseded {
            md.push_str(&superseded_line(&real, old));
        }
    } else {
        md.push_str(&format!("{}. Radar: {}. Reference: {}.\n\n", real["dataset"].as_str().unwrap_or(""), real["radar"].as_str().unwrap_or(""), real["reference"].as_str().unwrap_or("")));
        md.push_str("| Resting windows | n | bias | SD | 95 % LoA (CI) | MAE | p95 |\n|---|---|---|---|---|---|---|\n");
        md.push_str(&agreement_row("every estimate", &real["resting"]["all"], ""));
        md.push_str(&agreement_row("peak-quality gate", &real["resting"]["qualityGated"], ""));
    }
    md.push_str(&format!(
        "\nReference check (not a filter): counted breaths and the impedance's dominant frequency differ by a median {} /min; {} % of windows within 2 /min. Breath holds (Apnea scenario): {} of {} hold windows refused by the peak-quality gate.\n\n",
        f(&real["referenceCheck"]["medianAbsGapToDominantBpm"], 2),
        f(&(real["referenceCheck"]["shareWithin2Bpm"].as_f64().unwrap_or(0.0) * 100.0).into(), 0),
        real["apnea"]["holdWindowsRefused"],
        real["apnea"]["holdWindows"]
    ));
    if parralejo.is_some() || leecho.is_some() {
        md.push_str("What this dataset does not test: the A121's pulsed front end and distance determination, the modulation-SNR gate, older residents, duvets, sleep, and the 1.6 m ceiling geometry.\n\n");
        md.push_str("## More real data (pre-registered; adopts nothing)\n\n");
        if let Some(p) = &parralejo {
            md.push_str(&parralejo_section(p));
            md.push_str("What it does not test: the A121, the product's distance determination and gates other than the peak-quality gate, the ceiling geometry, sleep, and duvets.\n\n");
        }
        if let Some((s, n)) = &leecho {
            md.push_str(&leecho_section(s, n));
            md.push_str("What it does not test: the A121 (this is a 7.3 GHz impulse radar), the ceiling geometry (the mounting is not documented), the product's distance determination and gates other than the peak-quality gate, and the chest (the reference is abdominal only).\n\n");
        }
    } else {
        md.push_str("What the real data does not test: the A121's pulsed front end and distance determination, the modulation-SNR gate, older residents, duvets, sleep, and the 1.6 m ceiling geometry.\n\n");
    }
    md.push_str(&open_items(&val, pause_runs.as_ref()));
    md.push_str(SOURCES);
    std::fs::write(&out, md).unwrap();
    println!("wrote {}", out.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The breath-pause selection's committed result files, beside its pre-registration.
    fn committed() -> PauseRuns {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/results");
        PauseRuns::load(&d.join("breathing_pause_choice.json"), &d.join("breathing_pause_summary.json"), &d.join("breathing_pause_first_choice.json"), &d.join("breathing_pause_first_summary.json"))
    }

    /// The section as the engineering review approved it (2026-11-23), word for word.
    const APPROVED_SECTION: &str = r#"## Breath pauses and shallow breaths (pre-registered selection, N-56)

The ceiling radar's rate method and a withholding test inside the window were chosen on whole nights by docs/results/breathing_pause_preregistration.md: 16 validation nights (seeds 1200–1215) and 16 test nights (9200–9215), each 7 h asleep, with the 20 mm lens. There were 24 candidates against the product as it was (K0: zero crossings counted, nothing withheld). The choice was mechanical on validation, and the test split was scored once, for the chosen candidate and K0. The record is docs/results/breathing_pause_results.md.

- First result (2026-11-23, at 65eed848): no candidate met all five constraints. The nearest, CountAdv with the contrast test at 0.3, reported 90.63 % of the event-free windows, against the bound of 92.80 − 2.0 = 90.80 %.
- Amendment 1 (post-hoc, after that result): constraint (d)'s event-free bound went from 2.0 to 2.5 percentage points. No other bar changed, and there is no further amendment of the bars in this cycle.
- Outcome (at 43d1e514): CountAdv was chosen on validation, the only candidate to meet all five. It counts breaths from the window's extrema, and it withholds a window whose smallest quarter RMS is below 0.3 of its largest; the autocorrelation test is off. It is frozen in the product (vigil-radar CEILING_RATE_METHOD and CEILING_MIN_AMPLITUDE_CONTRAST; flag Pause).

| test split, scored once | reported of produced | bias | SD | 95 % LoA (CI) | MAE | p95 | asleep outside 4.1 /min |
|---|---|---|---|---|---|---|---|
| K0, the product before | 40400 of 41248 | -0.40 | 2.47 | -5.23 to +4.44 (±0.04) | 1.136 | 5.63 | 3083 of 37954 (8.1 %), P = 5.6e-146 |
| frozen | 37230 of 41248 | +0.28 | 2.24 | -4.12 to +4.67 (±0.04) | 0.760 | 3.22 | 1380 of 34894 (4.0 %), P = 1.0000 |

The test bar (P ≥ 0.025 at 4.1 /min on the asleep test estimates, and MAE ≤ 1.0) is met.

VALIDATED_LOA_BPM re-derives by its rule to 4.7 on the frozen candidate's test estimates (the larger limit, 4.670, rounded up). That is above 4.1, so it is not adopted, and 4.1 stays by ruling. Both facts hold on the split. 4.1 bounds the errors empirically: 4.0 % of the asleep test estimates are beyond it, inside the day check's 5 % test. The parametric limits are wider because the errors' tails are heavy (p95 3.22 /min). On the same split, K0's limits re-derive to 5.3.

The costs, on the test split against K0:
- The time covered by a reported estimate falls from 94.3 % to 86.9 %.
- 8.0 event-free windows are withheld per hour of event-free sleep (none before).
- The bias goes from -0.40 to +0.28 /min: the product now reads slightly high on average.
- Real pauses are not all withheld. Per truth event of at least 10 s, the mean share of its windows withheld is:
  - centralApnoea 50 % (42 events);
  - obstructiveApnoea 38 % (407);
  - centralHypopnoea 36 % (113);
  - obstructiveHypopnoea 37 % (1115);
  - postSighPause 40 % (5).

  The rest of those windows are still reported.

A withheld window reports no rate, with flag Pause; no care event is raised (the pre-registration's section 8).
"#;

    /// The section renders the approved text exactly, every number read from the committed files.
    #[test]
    fn the_breath_pause_section_renders_the_approved_text_from_the_committed_runs() {
        let p = committed();
        assert_eq!(pause_section(&p), format!("{APPROVED_SECTION}\n"));
        assert!(p.preregistration_path.ends_with("breathing_pause_preregistration.md"));
    }

    /// With the breath-pause runs the open items carry the approved four lines in place of
    /// the earlier apnoea and hypopnoea items; without them, the earlier items stay.
    #[test]
    fn the_open_items_follow_the_breath_pause_freeze() {
        let val = serde_json::json!({});
        let with = open_items(&val, Some(&committed()));
        for line in [
            "- Obstructive apnoeas: the ceiling radar now withholds part of their windows (38 % on average, the breath-pause section) and reports a rate through the rest; detecting the apnoea itself (an amplitude drop against a pre-event baseline, chest against abdomen) is not built.\n",
            "- Hypopnoeas: zero-crossing counting misses shallow breaths that stay under its hysteresis (the D-29 section); the ceiling radar counts extrema since the breath-pause selection, and the robot's head radar still counts zero crossings.\n",
            "- Extrema counting has no real-data validation: the held-out real-data rule above validated zero-crossing counting.\n",
            "- VALIDATED_LOA_BPM: re-derived 4.7 under the frozen breath-pause candidate, not adopted; 4.1 stays by ruling (the breath-pause section).\n",
        ] {
            assert!(with.contains(line), "{with}");
        }
        assert!(!with.contains("Hypopnoeas with counting") && !with.contains("with either rate method"), "{with}");
        let without = open_items(&val, None);
        assert!(without.contains("Hypopnoeas with counting") && without.contains("with either rate method") && !without.contains("Extrema counting"), "{without}");
        assert!(with.find("Obstructive apnoeas").unwrap() < with.find("D-29 on hardware").unwrap());
    }
}
