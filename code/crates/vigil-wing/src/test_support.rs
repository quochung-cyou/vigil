//! Test support, not part of the crate's API (hidden from its docs): a setup
//! that more than one of this package's own tests share, written once.

/// A perceiver of the standard apartment's ceiling camera (the default
/// perception model with its sidecar, the apartment's room context and a fixed
/// calibration), for the tools' own tests of the room frame they set
/// (vigil_perception_trace and vigil_reperceive, one test each).
#[doc(hidden)]
pub fn apartment_perceiver() -> vigil_perception::Perceiver {
    let model = vigil_world::world::default_perception_model();
    let net = vigil_perception::Model::load(&model).expect("the default perception model loads");
    let info = vigil_perception::ModelInfo::for_model(&model).expect("the default perception model's sidecar reads");
    let apt = vigil_world::apartment::build();
    let room = vigil_perception::RoomContext::from_layout(&apt.layout, apt.places.standing_at_bed, apt.places.mattress_m);
    let calib = vigil_perception::Calibration::from_hfov(320, 180, 102.0, [4.38, 0.12, 2.36], [-0.62, 0.55, -0.56]);
    vigil_perception::Perceiver::with_config(net, info, calib, room, Default::default())
}
