//! Simulator side of the robot's onboarding map: the true sites, the
//! robot's physics during the scan, the run loop, the scores against the
//! authored ground truth, and the website's mapping replay.

pub mod cli;
pub mod depth;
pub mod map_quality;
pub mod drive;
/// The held morphological room step (RECON-IMPL's impl-02), evaluation only:
/// not the product's room step (vigil_mapping::structure's), kept so its
/// recorded checks reproduce. No product crate depends on this crate.
pub mod morphological;
pub mod provenance;
pub mod recon;
pub mod replay;
pub mod run;
pub mod score;
pub mod site;
pub mod structure_score;
/// Amendment 9's Voronoi room segmentation, evaluation only (stopped under
/// Amendment 10), kept so its recorded checks reproduce.
pub mod voronoi;
