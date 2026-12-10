/**
 * The data contract between the Rust simulator / gateway and this website.
 *
 * Every type here is generated from the `vigil-contract` crate by ts-rs
 * (`cd ../code && cargo test -p vigil-contract`) into `./generated`. Never edit
 * the generated files; change the Rust structs and regenerate instead.
 *
 * Units: metres, seconds, radians. World frame: x east, y north, z up.
 * Floor-plan points are `[x, y]`. Convert to three.js only via `@/scene/coords`.
 */
export type { BreathingSample } from './generated/BreathingSample';
export type { CareEvent } from './generated/CareEvent';
export type { ChipSpec } from './generated/ChipSpec';
export type { DeviceKind } from './generated/DeviceKind';
export type { DeviceSpec } from './generated/DeviceSpec';
export type { EventKind } from './generated/EventKind';
export type { FloorMaterial } from './generated/FloorMaterial';
export type { Furniture } from './generated/Furniture';
export type { FurnitureKind } from './generated/FurnitureKind';
export type { Layout } from './generated/Layout';
export type { LightMode } from './generated/LightMode';
export type { ObjectFrame } from './generated/ObjectFrame';
export type { Opening } from './generated/Opening';
export type { OpeningKind } from './generated/OpeningKind';
export type { PersonFrame } from './generated/PersonFrame';
export type { BodyPose } from './generated/BodyPose';
export type { BoneRotation } from './generated/BoneRotation';
export type { ClipLayer } from './generated/ClipLayer';
export type { PersonState } from './generated/PersonState';
export type { DuvetCover } from './generated/DuvetCover';
export type { LyingSide } from './generated/LyingSide';
export type { Posture } from './generated/Posture';
export type { Recording } from './generated/Recording';
export type { RecordingMeta } from './generated/RecordingMeta';
export type { ResidentInfo } from './generated/ResidentInfo';
export type { RobotMode } from './generated/RobotMode';
export type { RobotSpec } from './generated/RobotSpec';
export type { RobotState } from './generated/RobotState';
export type { Role } from './generated/Role';
export type { Room } from './generated/Room';
export type { RoomKind } from './generated/RoomKind';
export type { SensorKind } from './generated/SensorKind';
export type { SensorSpec } from './generated/SensorSpec';
export type { Severity } from './generated/Severity';
export type { Wall } from './generated/Wall';
export type { WorldFrame } from './generated/WorldFrame';
export type { Zone } from './generated/Zone';
export type { ZoneKind } from './generated/ZoneKind';

// Robot's-eye data (optional in a Recording).
export type { BreathingSpectrum } from './generated/BreathingSpectrum';
export type { SpectrumEstimate } from './generated/SpectrumEstimate';
export type { LidarSpec } from './generated/LidarSpec';
export type { NavMap } from './generated/NavMap';
export type { RadarTrace } from './generated/RadarTrace';
export type { TraceSegment } from './generated/TraceSegment';

// The 24-hour ward day (DayRecording).
export type { DayMeta } from './generated/DayMeta';
export type { DayFrames } from './generated/DayFrames';
// Where the day's numbers come from (vigil-insights provenance).
export type { Provenance } from './generated/Provenance';
export type { ProvenanceKind } from './generated/ProvenanceKind';
export type { DayRecording } from './generated/DayRecording';
export type { EpisodeRef } from './generated/EpisodeRef';
export type { MobilitySummary } from './generated/MobilitySummary';
export type { ResidentDay } from './generated/ResidentDay';
export type { RobotActivity } from './generated/RobotActivity';
export type { SleepSummary } from './generated/SleepSummary';
export type { StateSpan } from './generated/StateSpan';
export type { Visit } from './generated/Visit';
export type { VisitKind } from './generated/VisitKind';
export type { WardRoom } from './generated/WardRoom';

// A whole care-home wing at night (WingRecording, vigil-wing).
export type { ApartmentSummary } from './generated/ApartmentSummary';
export type { DetectionScore } from './generated/DetectionScore';
export type { SpaceRole } from './generated/SpaceRole';
export type { StaffInfo } from './generated/StaffInfo';
export type { StaffVisitRecord } from './generated/StaffVisitRecord';
export type { WingApartment } from './generated/WingApartment';
export type { WingEvent } from './generated/WingEvent';
export type { WingFrame } from './generated/WingFrame';
export type { WingMeta } from './generated/WingMeta';
export type { WingObject } from './generated/WingObject';
export type { WingPerson } from './generated/WingPerson';
export type { WingRecording } from './generated/WingRecording';
export type { WingRobot } from './generated/WingRobot';
export type { WingSpace } from './generated/WingSpace';

// The home run's night log (HomeNightLog, vigil-wing): the product's outputs and the truth, per apartment.
export type { HomeNightLog } from './generated/HomeNightLog';
export type { StateChange } from './generated/StateChange';

// The room nodes' alarm episodes (vigil_care::episode), as they recorded and uplinked them.
export type { AlarmEpisode } from './generated/AlarmEpisode';
export type { EpisodeRaise } from './generated/EpisodeRaise';
export type { EpisodeUpdate } from './generated/EpisodeUpdate';

// Room-node camera perception (vigil-perception) and its scores (vigil_perception_eval).
export type { ClassScore } from './generated/ClassScore';
export type { FallScores } from './generated/FallScores';
export type { FrameTiming } from './generated/FrameTiming';
export type { PerceivedObject } from './generated/PerceivedObject';
export type { PerceivedPerson } from './generated/PerceivedPerson';
export type { PerceivedPosture } from './generated/PerceivedPosture';
export type { PerceptionFrame } from './generated/PerceptionFrame';
export type { PerceptionRecording } from './generated/PerceptionRecording';
export type { PerceptionReport } from './generated/PerceptionReport';
export type { PerceptionSpec } from './generated/PerceptionSpec';
export type { PerceptionTiming } from './generated/PerceptionTiming';
export type { RealDatasetResult } from './generated/RealDatasetResult';
export type { VariantScores } from './generated/VariantScores';
export type { RobotStreamManifest } from './generated/RobotStreamManifest';
export type { PointCloudFrame } from './generated/PointCloudFrame';
export type { PointCloudManifest } from './generated/PointCloudManifest';
export type { RobotVideo } from './generated/RobotVideo';
// A generated folder's manifest.json entries (vigil-contract site_files).
export type { Reduction } from './generated/Reduction';
export type { SiteFileEntry } from './generated/SiteFileEntry';
export type { UncalibratedAidPlace } from './generated/UncalibratedAidPlace';
export type { UncalibratedReason } from './generated/UncalibratedReason';
// The robot's onboarding map (vigil-mapping) and its replay.
export type { DoorState } from './generated/DoorState';
export type { MapReplayManifest } from './generated/MapReplayManifest';
export type { MappedDoor } from './generated/MappedDoor';
export type { MappedFurniture } from './generated/MappedFurniture';
export type { MappedPlaces } from './generated/MappedPlaces';
export type { MappedRoom } from './generated/MappedRoom';
export type { MappedZone } from './generated/MappedZone';
export type { MappingQuality } from './generated/MappingQuality';
export type { MeshRef } from './generated/MeshRef';
export type { OccupancyGrid } from './generated/OccupancyGrid';
export type { OccupancyState } from './generated/OccupancyState';
export type { ProposalStatus } from './generated/ProposalStatus';
export type { RegisteredSensor } from './generated/RegisteredSensor';
export type { ReplayGrid } from './generated/ReplayGrid';
export type { ReplayObject } from './generated/ReplayObject';
export type { ReplayProvenance } from './generated/ReplayProvenance';
export type { ReplaySection } from './generated/ReplaySection';
export type { SiteMap } from './generated/SiteMap';
export type { SiteRegistration } from './generated/SiteRegistration';

// Robot hardware export (vigil-contract hardware.rs, written by vigil-hw).
export type { BatteryView } from './generated/BatteryView';
export type { BomLineView } from './generated/BomLineView';
export type { BuildState } from './generated/BuildState';
export type { CheckRule } from './generated/CheckRule';
export type { DatasheetNumberView } from './generated/DatasheetNumberView';
export type { DatasheetView } from './generated/DatasheetView';
export type { DesignCheck } from './generated/DesignCheck';
export type { HardwareExport } from './generated/HardwareExport';
export type { HwChip } from './generated/HwChip';
export type { HwDevice } from './generated/HwDevice';
export type { HwNumber } from './generated/HwNumber';
export type { InventoryItem } from './generated/InventoryItem';
export type { OpenItem } from './generated/OpenItem';
export type { MassBudget } from './generated/MassBudget';
export type { MassPart } from './generated/MassPart';
export type { MujocoReport } from './generated/MujocoReport';
export type { NumberTag } from './generated/NumberTag';
export type { PowerBudgetView } from './generated/PowerBudgetView';
export type { PowerLoad } from './generated/PowerLoad';
export type { RobotGeometry } from './generated/RobotGeometry';
export type { SafetyCheckReport } from './generated/SafetyCheckReport';
export type { SafetyScenario } from './generated/SafetyScenario';
export type { WiringLinkView } from './generated/WiringLinkView';
export type { WiringNodeView } from './generated/WiringNodeView';
export type { WiringView } from './generated/WiringView';
export type { RunCalendar } from './generated/RunCalendar';
/** The run calendar's examples (vigil_contract::calendar::wall_clock_cases), for every reader's test. */
export { default as WALL_CLOCK_CASES } from './generated/wallClockCases.json';
export type { DoorFrame } from './generated/DoorFrame';
export type { DoorLeaf } from './generated/DoorLeaf';
export type { HingeEnd } from './generated/HingeEnd';
/**
 * The door leaf's geometry on sampled layouts and angles, as
 * vigil_contract::door::leaf_box gives it (written by vigil-scene's
 * `write_the_door_leaf_for_the_web`), for the website port's test.
 */
export { default as DOOR_LEAF_CASES } from './generated/doorLeafCases.json';
/** Every door leaf's material as the scene manifest gives it (`door_wood`), written beside the cases. */
export { default as DOOR_LEAF_MATERIAL } from './generated/doorLeafMaterial.json';
/**
 * The note beside every simulated carer's response time (audit C-09), written
 * by vigil-world's test next to the [D] timings (vigil_world::staff::TIMING_NOTE).
 */
export { default as STAFF_TIMING_NOTE } from './generated/staffTimingNote.json';
/**
 * The scores note's facts by key, each a short and a full form, written by
 * vigil-perception-lab's test (vigil_perception_lab::scores_note); it may hold
 * none. No page shows it.
 */
export { default as PERCEPTION_SCORES_NOTE } from './generated/perceptionScoresNote.json';

export { CONTRACT_VERSION } from './version';
export type { AsmBody } from './generated/AsmBody';
export type { AsmCable } from './generated/AsmCable';
export type { AsmClip } from './generated/AsmClip';
export type { AsmDim } from './generated/AsmDim';
export type { AsmEnd } from './generated/AsmEnd';
export type { AsmFeature } from './generated/AsmFeature';
export type { AsmField } from './generated/AsmField';
export type { AsmGrommet } from './generated/AsmGrommet';
export type { AsmPart } from './generated/AsmPart';
export type { AsmPlug } from './generated/AsmPlug';
export type { AsmSignal } from './generated/AsmSignal';
export type { AsmShape } from './generated/AsmShape';
export type { AsmWaypoint } from './generated/AsmWaypoint';
export type { AssemblyExport } from './generated/AssemblyExport';
export type { AssemblyFinding } from './generated/AssemblyFinding';
export type { CableKind } from './generated/CableKind';
export type { CableSection } from './generated/CableSection';
export type { DeviceAssembly } from './generated/DeviceAssembly';
export type { FeatureKind } from './generated/FeatureKind';
export type { FeatureForm } from './generated/FeatureForm';
export type { FieldKind } from './generated/FieldKind';
export type { FindingSeverity } from './generated/FindingSeverity';
export type { MakeProcess } from './generated/MakeProcess';
export type { PartModel } from './generated/PartModel';
export type { PartSupply } from './generated/PartSupply';

// Vigil Cloud: the multi-tenant API and the device protocol (vigil-contract cloud.rs).
export type { AlarmChange } from './generated/AlarmChange';
export type { AlarmRefusal } from './generated/AlarmRefusal';
export type { AlarmStage } from './generated/AlarmStage';
export type { AlarmView } from './generated/AlarmView';
export type { CommandOutcome } from './generated/CommandOutcome';
export type { CommandView } from './generated/CommandView';
export type { StaffActionKind } from './generated/StaffActionKind';
export type { ApartmentStatus } from './generated/ApartmentStatus';
export type { ApartmentTimeline } from './generated/ApartmentTimeline';
export type { ApartmentView } from './generated/ApartmentView';
export type { BreathingPoint } from './generated/BreathingPoint';
export type { CategorySpec } from './generated/CategorySpec';
export type { ChangeFeed } from './generated/ChangeFeed';
export type { CommissioningItemView } from './generated/CommissioningItemView';
export type { CommissioningView } from './generated/CommissioningView';
export type { AlarmThresholdsValue } from './generated/AlarmThresholdsValue';
export type { ConsentValue } from './generated/ConsentValue';
export type { SensorPlacementValue } from './generated/SensorPlacementValue';
export type { DataCategory } from './generated/DataCategory';
export type { DeviceView } from './generated/DeviceView';
export type { EventView } from './generated/EventView';
export type { LiveMessage } from './generated/LiveMessage';
export type { MeView } from './generated/MeView';
export type { AcceptInviteRequest } from './generated/AcceptInviteRequest';
export type { CreateInviteRequest } from './generated/CreateInviteRequest';
export type { InviteInfo } from './generated/InviteInfo';
export type { InviteView } from './generated/InviteView';
export type { MemberRole } from './generated/MemberRole';
export type { MapVersionView } from './generated/MapVersionView';
export type { MemberView } from './generated/MemberView';
export type { UpdateSiteRequest } from './generated/UpdateSiteRequest';
export type { MoveMethod } from './generated/MoveMethod';
export type { PostFallChecks } from './generated/PostFallChecks';
export type { SessionView } from './generated/SessionView';
export type { SiteView } from './generated/SiteView';
export type { TenantView } from './generated/TenantView';
export type { UnitView } from './generated/UnitView';
export type { ZoneView } from './generated/ZoneView';
// The map review's decisions and staff's own zones, and the exits confirmed on site (ledger N-22).
export type { AddZoneRequest } from './generated/AddZoneRequest';
export type { ApartmentExits } from './generated/ApartmentExits';
export type { ConfirmMapRequest } from './generated/ConfirmMapRequest';
export type { EditZoneRequest } from './generated/EditZoneRequest';
export type { ExitDoor } from './generated/ExitDoor';
export type { ExitsConfirmedValue } from './generated/ExitsConfirmedValue';
export type { ExitWatch } from './generated/ExitWatch';
export type { ExitWindowView } from './generated/ExitWindowView';
export type { ExitZoneView } from './generated/ExitZoneView';
export type { ItemStatus } from './generated/ItemStatus';
export type { SecureMeasure } from './generated/SecureMeasure';
export type { WindowCheck } from './generated/WindowCheck';
export type { ZoneOrigin } from './generated/ZoneOrigin';
// The rooms the robot drives, checked for step-downs (ledger N-31).
export type { ApartmentStepDowns } from './generated/ApartmentStepDowns';
export type { RoomStepCheck } from './generated/RoomStepCheck';
export type { StepDownRoomView } from './generated/StepDownRoomView';
export type { StepDownsConfirmedValue } from './generated/StepDownsConfirmedValue';
// The robot's care places, entered by staff for a confirmed map version (vigil-cloud places.rs).
export type { ApartmentPlaces } from './generated/ApartmentPlaces';
export type { CarePlacesValue } from './generated/CarePlacesValue';
// vigil-insights types the organisation pages read (vigil-contract insights.rs).
export type { FallRisk } from './generated/FallRisk';
export type { ResidentActivity } from './generated/ResidentActivity';
export type { ResidentInsightsView } from './generated/ResidentInsightsView';
export type { ResidentStatusCard } from './generated/ResidentStatusCard';
export type { ResidentView } from './generated/ResidentView';
export type { RiskSuggestion } from './generated/RiskSuggestion';
export type { SleepTimeline } from './generated/SleepTimeline';
