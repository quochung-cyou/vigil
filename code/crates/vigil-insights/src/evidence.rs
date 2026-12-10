//! The published findings the analysis and the suggestions rest on. Every
//! citation was checked against its PubMed record (NCBI E-utilities) or the
//! publisher's page on 2026-11-12; the findings quote the abstracts.

use vigil_contract::EvidenceRef;

/// One entry of the evidence table.
#[derive(Clone, Copy, Debug)]
pub struct Evidence {
    pub id: &'static str,
    pub citation: &'static str,
    pub finding: &'static str,
}

impl Evidence {
    pub fn to_ref(&self) -> EvidenceRef {
        EvidenceRef {
            id: self.id.into(),
            citation: self.citation.into(),
            finding: self.finding.into(),
        }
    }
}

/// Nocturia and falls (cross-sectional, 1,508 ambulatory older adults).
pub const STEWART_1992: Evidence = Evidence {
    id: "stewart1992",
    citation: "Stewart RB, Moore MT, May FE, Marks RG, Hale WE. Nocturia: a risk factor for falls in the elderly. \
               J Am Geriatr Soc. 1992;40(12):1217-1220. PMID 1447437.",
    finding: "Nocturia at least twice a night: odds ratio 1.84 (95% CI 1.05-3.22) for reported falls; \
              more than three times: 2.15 (1.04-4.44).",
};

/// Nocturia and falls (systematic review and meta-analysis, 9 longitudinal studies).
pub const PESONEN_2020: Evidence = Evidence {
    id: "pesonen2020",
    citation: "Pesonen JS, Vernooij RWM, Cartwright R, et al. The impact of nocturia on falls and fractures: \
               a systematic review and meta-analysis. J Urol. 2020;203(4):674-683. PMID 31347956.",
    finding: "Nocturia: pooled risk ratio 1.20 (95% CI 1.05-1.37) for falls; moderate-quality evidence as a \
              prognostic factor.",
};

/// Actigraphy-measured sleep and falls (2,978 women aged 70 and over, mean 84).
pub const STONE_2008: Evidence = Evidence {
    id: "stone2008",
    citation: "Stone KL, Ancoli-Israel S, Blackwell T, et al. Actigraphy-measured sleep characteristics and \
               risk of falls in older women. Arch Intern Med. 2008;168(16):1768-1775. PMID 18779464.",
    finding: "5 h or less of sleep a night: odds ratio 1.52 (1.03-2.24) for 2 or more falls in the next year; \
              sleep efficiency below 70%: 1.36 (1.07-1.74); indexes of sleep fragmentation were also associated \
              with falls.",
};

/// The national guideline the suggestions defer to.
pub const NICE_NG249: Evidence = Evidence {
    id: "nice-ng249",
    citation: "NICE guideline NG249. Falls: assessment and prevention in older people and in people 50 and over \
               at higher risk. National Institute for Health and Care Excellence; 29 April 2025.",
    finding: "1.1.1: do not use falls risk prediction tools to predict a person's risk of falling. 1.2.2: the \
              comprehensive falls assessment includes urinary continence, medication review, cognition and mood, \
              and gait, balance and mobility, among others.",
};

/// The sleep-scoring method family: movement from a contactless RF sensor, 30 s epochs.
pub const DE_CHAZAL_2011: Evidence = Evidence {
    id: "dechazal2011",
    citation: "De Chazal P, Fox N, O'Hare E, et al. Sleep/wake measurement using a non-contact biomotion sensor. \
               J Sleep Res. 2011;20(2):356-366. PMID 20704645.",
    finding: "Movement-based sleep/wake scoring of a contactless radio-frequency sensor on 30 s epochs against \
              polysomnography (113 sleep-laboratory patients): accuracy 78%, sleep sensitivity 87.3%, wake \
              sensitivity 50.1%, total sleep time overestimated by 19 min on average.",
};

/// The window-of-activity sleep scoring this crate's classifier takes its form from.
pub const COLE_1992: Evidence = Evidence {
    id: "cole1992",
    citation: "Cole RJ, Kripke DF, Gruen W, Mullaney DJ, Gillin JC. Automatic sleep/wake identification from \
               wrist activity. Sleep. 1992;15(5):461-469. PMID 1455130.",
    finding: "Sleep/wake scored from a weighted window of activity around each epoch; about 88% agreement with \
              polysomnography (41 subjects).",
};

/// Comprehensive falls assessment items (NICE NG249 1.2.2) a suggestion asks staff to review.
pub const REVIEW_URINARY_CONTINENCE: &str = "Urinary continence (NICE NG249 1.2.2)";
pub const REVIEW_MEDICATION: &str = "Medication review (NICE NG249 1.2.2)";
pub const REVIEW_COGNITION_MOOD: &str = "Cognition and mood (NICE NG249 1.2.2)";
pub const REVIEW_GAIT_MOBILITY: &str = "Gait, balance and mobility (NICE NG249 1.2.2)";
