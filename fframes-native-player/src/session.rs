//! Local request/reply interface to one running preview. Only the window thread edits the project.
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tempfile::{NamedTempFile, TempDir};
use winit::event_loop::EventLoopProxy;

use crate::app::PlayerEvent;

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, clap::Args)]
#[serde(deny_unknown_fields)]
pub struct TrackPatch {
    #[arg(long)]
    pub muted: Option<bool>,
    #[arg(long)]
    pub solo: Option<bool>,
    #[arg(long)]
    pub locked: Option<bool>,
}

/// Display changes only. Zoom never edits region timing or audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ViewportAction {
    /// Magnify the time axis so regions appear wider.
    WiderRegions,
    /// Show more time so regions appear narrower.
    NarrowerRegions,
    TallerRows,
    ShorterRows,
    #[value(name = "earlier")]
    #[serde(rename = "earlier")]
    PanEarlier,
    #[value(name = "later")]
    #[serde(rename = "later")]
    PanLater,
    Reset,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum RegionSelectionMode {
    #[default]
    Replace,
    Toggle,
    Range,
    AddRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum TrackDirection {
    Up,
    Down,
}

/// Source drawn in the Arrange overview, independent of the main preview.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum OverviewStyle {
    #[default]
    VideoFrames,
    Strings,
}

#[derive(Debug, Serialize, Deserialize, clap::Subcommand)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionCommand {
    /// Read project conversation, queue, and currently undoable agent turn.
    GetAgentChat,
    /// Inspect global Agent settings, dependencies and environment overrides.
    GetAgentSettings,
    /// Set an Agent option or preset: auto (optimized), iterative (optimized), legacy (unoptimized).
    SetAgentSettings {
        key: String,
        value: String,
    },
    /// Find placed regions by sample filename. Supply an asset ID for ten placements at offset.
    SearchRegionsBySampleName {
        query: String,
        #[arg(long)]
        asset_id: Option<String>,
        #[arg(long, default_value_t = 0)]
        #[serde(default)]
        offset: usize,
    },
    /// Read a page of recorded Agent tool groups or call details.
    GetAgentActivity {
        #[arg(long)]
        turn_id: Option<String>,
        #[arg(long)]
        tool: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        sample: Option<String>,
        #[arg(long)]
        group: Option<usize>,
        #[arg(long, default_value_t = 0)]
        #[serde(default)]
        offset: usize,
        #[arg(long)]
        #[serde(default)]
        details: bool,
    },
    /// List regions affected by a completed Agent turn, with their current locations.
    ListAgentTurnRegions {
        turn: String,
    },
    /// Inspect or act on a media reference issued by a tool in this chat turn.
    AgentMediaCitation {
        turn: String,
        token: String,
        #[arg(value_parser=["details","audition","library","project"])]
        action: String,
    },
    /// Find registered packs and subfolders for chat autocomplete, without changing a pool.
    SearchAgentLibraryFolders {
        #[arg(default_value = "")]
        query: String,
    },
    /// Set the project composer preferences without starting a provider.
    SetAgentComposer {
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        /// Reasoning effort, or default to let the provider choose.
        #[arg(long)]
        effort: Option<String>,
        /// Codex speed: standard, fast or ultrafast where supported.
        #[arg(long)]
        speed: Option<String>,
        #[arg(long,action=clap::ArgAction::Set)]
        plan: Option<bool>,
    },
    /// Send or queue a project message with frozen references.
    SendAgentMessage {
        text: String,
        #[arg(long, default_value = "codex")]
        provider: String,
        #[arg(long, default_value = "")]
        model: String,
        /// Reasoning effort, or default to let the provider choose.
        #[arg(long)]
        effort: Option<String>,
        /// Codex speed: standard, fast or ultrafast where supported.
        #[arg(long)]
        speed: Option<String>,
        #[arg(long)]
        plan: bool,
    },
    EditQueuedAgentMessage {
        id: String,
        text: String,
    },
    RemoveQueuedAgentMessage {
        id: String,
    },
    ImplementAgentPlan {
        id: String,
    },
    UndoAgentTurn {
        id: String,
    },
    StopAgentTurn,
    ResumeAgentQueue,
    /// Current project, document session, assets, and recent projects.
    GetProject,
    /// Register a local audio folder or rescan its existing index.
    RegisterLibrary {
        path: std::path::PathBuf,
    },
    /// Roll all regions across the supplied tracks in one undo step.
    RollTracks {
        /// Leave blocked tracks unchanged and report each skipped track and reason.
        #[arg(long)]
        skip_affected: bool,
        #[arg(required = true)]
        tracks: Vec<String>,
    },
    /// Roll one whole track or only the supplied region IDs.
    RollRegions {
        track: String,
        #[arg(long, conflicts_with = "region", required_unless_present = "region")]
        entire_track: bool,
        #[arg(long, required_unless_present = "entire_track")]
        region: Vec<String>,
    },
    SetRollMenu {
        track: Option<String>,
    },
    ListLibraries,
    /// Read authored tags, technical properties, and independent analysis availability.
    GetLibrarySampleMetadata {
        library: String,
        path: String,
    },
    /// List supported measurement families, scopes, algorithms and reserved capabilities.
    GetLibraryAnalysisCapabilities,
    /// Discover installed AU and VST3 binaries without loading them.
    ListAudioPlugins {
        query: Option<String>,
    },
    /// Query the installed plug-in's identity and normalized parameters.
    InspectAudioPlugin {
        plugin: String,
    },
    /// Read an applied asset's editable render recipe.
    GetPluginClip {
        asset: String,
    },
    /// Remove one plug-in from the open Sample Editor chain (slot 1 is the first).
    RemoveSamplePlugin {
        slot: usize,
    },
    /// Set one Sample Editor draft lane. Stage 0 is the source, 1 is the first effect.
    SetPluginInterpolation {
        parameter: String,
        #[arg(value_parser=["step","linear","smooth"])]
        mode: String,
        #[arg(long, default_value_t = 0)]
        stage: usize,
        /// Load the saved take when it is not already the active draft.
        #[arg(long)]
        asset: Option<String>,
    },
    /// Edit the visible sample automation lane or audition the live effect chain.
    SampleAutomation {
        #[arg(value_parser=["grid","snap","select","clear","value","segment","bend","shape","range","cycles","depth","live","stop","tempo","song-tempo","arrange-region"])]
        action: String,
        /// Grid unit, snap spacing, point beat/value, segment mode, bend (-1..1), range, or shape (sine, triangle, square, saw, saw-down, pulse, staircase, pump, envelope).
        value: Option<String>,
    },
    /// Replace automation points for one plug-in stage in the open draft.
    SetPluginAutomation {
        points: String,
        #[arg(long, default_value_t = 0)]
        stage: usize,
    },
    /// Start or revise a temporary offline plug-in render.
    RenderAudioPlugin {
        request: String,
    },
    /// Process a library file, hit or project source on a worker. No project edit.
    RunAudioProcessing {
        request: String,
    },
    GetAudioProcessing {
        id: Option<String>,
    },
    CancelAudioProcessing {
        id: String,
    },
    /// Listen to an output without moving the playhead. Omit the index to stop.
    AuditionAudioProcessing {
        id: String,
        output: Option<usize>,
    },
    /// Import a result or perform one undoable arrangement edit.
    ApplyAudioProcessing {
        id: String,
        request: String,
    },
    /// Reveal this exact temporary audio result without playing or applying it.
    ShowAudioProcessingResult {
        id: String,
    },
    SetAudioProcessingBrowser {
        #[arg(action=clap::ArgAction::Set)]
        open: bool,
        #[arg(long)]
        input: Option<String>,
        #[arg(long)]
        other: Option<String>,
    },
    /// Retry only failed files with action retry_failed, library ID in library, group audio, metadata, semantic or harmonic.
    /// Manage semantic analysis or derived tags. JSON action indexing accepts op pause or resume. Use group all without a library for global pause, or pass library with group all, catalog, analysis, semantic, harmonic or tags. Action harmonic accepts op install, verify, enable, disable, refresh, remove or status. Use library with enable or disable. Action tags accepts configure, inspect, vocabulary, import, remove_term, correct, refresh, cancel or clear.
    SemanticLibrary {
        request: String,
    },
    /// Read indexing controls, semantic model, library indexing and derived tag state.
    GetSemanticLibrary,
    /// Submit an optional corpus operation. Ordinary library searches stay exact.
    RunCorpusOperation {
        request: String,
    },
    /// Read the latest corpus job, optionally checking its ID.
    GetCorpusJob {
        id: Option<String>,
    },
    CancelCorpusJob {
        id: String,
    },
    SetCorpusBrowser {
        #[arg(action=clap::ArgAction::Set)]
        open: bool,
    },

    /// Inspect a library file, a zero-based hit, or a region's original source. No arguments closes the inspector.
    SetLibraryInspection {
        source: Option<String>,
        #[arg(long)]
        region: Option<String>,
        #[arg(long)]
        slice: Option<usize>,
        #[arg(long)]
        slice_set: Option<String>,
    },
    /// Submit an inspection curve, range or detector request as JSON. Omit to cancel.
    SetLibraryInspectionDetail {
        request: Option<String>,
    },
    /// Start or stop audition of the inspected source interval.
    AuditionLibraryInspection {
        #[arg(action=clap::ArgAction::Set)]
        playing: bool,
    },
    /// Start a read-only ranked search. Supply a JSON query, then poll by request ID.
    FindLibraryMatches {
        query: String,
    },
    /// Read progress or results of a library search.
    GetLibraryMatches {
        id: String,
    },
    /// Cancel a library search by request ID.
    CancelLibraryMatches {
        id: String,
    },
    /// Run a JSON search in Libraries, or return to the previous folder with no argument.
    SetLibraryMatchSearch {
        query: Option<String>,
    },
    /// Select a zero-based result in the visible search without starting audition.
    SelectLibraryMatchResult {
        id: String,
        index: usize,
    },
    /// Correct library loop BPM and first beat in seconds. Omit both to clear.
    SetLibraryRhythmTiming {
        source: String,
        bpm: Option<f64>,
        origin: Option<f64>,
    },
    /// Audition exact source intervals. Aligned shifts candidate pitch to match reference tempo.
    AuditionLibraryMatch {
        id: String,
        #[arg(value_parser=["reference","candidate","together","aligned","stop"])]
        mode: String,
        #[arg(long)]
        result: Option<usize>,
    },
    /// Start a mix report with an optional JSON scope, or show, poll or cancel the active report.
    AnalyzeMix {
        request: Option<String>,
    },
    /// Analyze a paged Energy Map with optional JSON scope, status, show or cancel.
    AnalyzeEnergyMap {
        request: Option<String>,
    },
    /// Show or hide the Arrange Energy Map and configure the lane.
    SetEnergyMapView {
        #[arg(action=clap::ArgAction::Set)]
        visible: bool,
        #[arg(long,value_parser=["master","selected"])]
        scope: Option<String>,
        #[arg(long,value_parser=["loudness","bands","activity"])]
        mode: Option<String>,
        #[arg(long,value_parser=clap::value_parser!(u16).range(80..=300))]
        height: Option<u16>,
        #[arg(long)]
        refresh: bool,
    },
    /// Analyze selected regions or JSON regions, asset_id or source. Poll with status, cancel, or JSON op status and paging.
    AnalyzeHarmony {
        request: String,
    },
    /// Toggle the read-only Arrange harmonic panel. Height is in logical pixels.
    SetHarmonicView {
        #[arg(action=clap::ArgAction::Set)]
        visible: bool,
        #[arg(long)]
        height: Option<u16>,
    },
    /// Start rhythm analysis with a JSON source and tempo, or show, poll or cancel the active report.
    AnalyzeRhythmGrid {
        request: String,
    },
    /// Read measured signal descriptors and onset times for one indexed file.
    GetLibrarySampleAnalysis {
        library: String,
        path: String,
        /// Return only one detected slice, using a zero-based index.
        #[arg(long, conflicts_with = "summary_only")]
        slice: Option<usize>,
        /// Omit the per-slice vectors.
        #[arg(long)]
        #[serde(default)]
        summary_only: bool,
    },
    /// Detect known metadata catalogs matching indexed library paths.
    DetectMetadataSources {
        library: String,
    },
    /// Preview catalog or CSV metadata without modifying the library.
    PreviewMetadataSource {
        library: String,
        source: String,
        #[arg(long)]
        csv: Option<std::path::PathBuf>,
        #[arg(long, default_value = "path")]
        column: String,
    },
    /// Save the reviewed snapshot without rescanning audio.
    AttachMetadataSource {
        library: String,
        preview_id: String,
    },
    /// Request the native folder picker, removal confirmation or metadata review. Read the outcome with list-libraries.
    RequestLibraryAction {
        action: crate::projects::LibraryAction,
        #[arg(long)]
        library: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    /// Rescan a registered root and refresh changed file metadata.
    RefreshLibrary {
        library: String,
    },
    /// Locate a moved library on this machine, retaining its ID and relative pool scopes.
    RelocateLibrary {
        library: String,
        path: std::path::PathBuf,
    },
    /// Remove a machine-local library registration without deleting files or editing song pools.
    RemoveLibrary {
        library: String,
    },
    /// Read the current folder, contents, target and effective folder memberships.
    GetLibraryBrowser,
    /// Show the Project, Libraries or Sample Editor tab in the media pane.
    SetMediaTab {
        #[arg(value_parser=["libraries","project","editor"])]
        tab: String,
    },
    /// Scroll the Libraries tab or focus its search field.
    SetLibraryViewport {
        #[arg(long)]
        scroll: Option<f32>,
        #[arg(long)]
        search_focus: Option<bool>,
    },
    /// Open a registered LIBRARY_ID/subfolder, or return to all libraries.
    NavigateLibraryFolder {
        folder: Option<String>,
    },
    SetLibraryLayout {
        layout: crate::projects::library::LibraryLayout,
    },
    SetLibraryPoolMenu {
        #[arg(action=clap::ArgAction::Set)]
        open: bool,
    },
    /// Include or exclude the entire subtree in the song or specified track pool.
    SetPoolFolderIncluded {
        folder: String,
        #[arg(action=clap::ArgAction::Set)]
        included: bool,
        #[arg(long)]
        track: Option<String>,
    },
    AuditionLibrarySample {
        sample: Option<String>,
        /// Zero-based hit in the default onset set. Omit to play the whole file.
        #[arg(long, requires = "sample")]
        slice: Option<usize>,
        #[arg(long)]
        track: Option<String>,
        #[arg(long)]
        scope: Vec<String>,
    },
    /// Explicitly analyze one project asset for character or semantic Roll. Poll get-roll-analysis.
    AnalyzeRollSource {
        asset_id: String,
        #[arg(value_enum)]
        filter: crate::projects::library::RollFilter,
    },
    /// Read the latest targeted Roll analysis in this project session.
    GetRollAnalysis,
    /// Read which source the track dice and roll-regions use.
    GetTrackRollSource {
        track: String,
    },
    /// Set semantic ranking, same_type or same_subtype, and required_tags within the active Roll source.
    SetSemanticRoll {
        track: String,
        settings: String,
    },
    /// Configure future Roll on one or more tracks. Repeat --track and supply a JSON change (only, folder, inherit, source, filter, reset-filters or auto-tags with choice). Use filter track-name to match the current track name.
    SetTrackRollState {
        #[arg(long = "track", required = true)]
        tracks: Vec<String>,
        change: crate::projects::library::RollChange,
    },
    GetLibraryPool {
        #[arg(long)]
        track: Option<String>,
    },
    SetLibraryPool {
        #[arg(long)]
        track: Option<String>,
        #[arg(long)]
        scope: Vec<String>,
        #[arg(long)]
        inherit: bool,
    },
    /// Search paths, tags and cached measurements. Combine text with repeatable tag: (embedded words, all required), note:, hit-note:, duration:, attack:, tail:, bpm:, key:, estimated-key: and density:. See get-library-analysis-capabilities.library_search.
    SearchLibrary {
        #[arg(long)]
        track: Option<String>,
        #[arg(long)]
        scope: Vec<String>,
        #[arg(long, default_value = "")]
        query: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    ImportLibrarySample {
        library: String,
        path: String,
        #[arg(long)]
        track: Option<String>,
        #[arg(long)]
        scope: Vec<String>,
    },
    SetLibraryBrowser {
        #[arg(long)]
        kind: Option<crate::projects::library::LibraryKind>,
        #[arg(action=clap::ArgAction::Set)]
        open: bool,
        #[arg(long)]
        track: Option<String>,
        #[arg(long, default_value = "")]
        query: String,
    },
    NewProject {
        folder: std::path::PathBuf,
    },
    OpenProject {
        path: std::path::PathBuf,
    },
    /// Review unused Roll copies. Repeat with --confirm REVIEW to remove them in one undo step.
    CleanUpProject {
        #[arg(long)]
        confirm: Option<String>,
    },
    SaveProjectAs {
        folder: std::path::PathBuf,
    },
    RemoveRecentProject {
        id: String,
    },
    LocateRecentProject {
        id: String,
        path: std::path::PathBuf,
    },
    /// Import audio into Project Media, optionally decoding to a floating-point WAV.
    ImportAudio {
        path: std::path::PathBuf,
        #[arg(long)]
        #[serde(default)]
        as_wav: bool,
    },
    RelinkAsset {
        asset_id: String,
        path: std::path::PathBuf,
    },
    /// Append multiple empty audio tracks in one undo step.
    AddAudioTracks {
        count: usize,
    },
    AddAudioTrack {
        name: Option<String>,
    },
    /// Place a sample at seconds, optionally overriding its saved start anchor.
    PlaceRegion {
        #[arg(long,value_parser=["beats","time"])]
        anchor: Option<String>,
        asset_id: String,
        track_id: String,
        seconds: f64,
    },
    SetFileMenu {
        #[arg(action=clap::ArgAction::Set)]
        open: bool,
    },
    /// Read transport, selection, track flags, grid, and sections.
    GetSessionState,
    /// Inspect the string label and overlapping regions at the playhead.
    GetTrackStringInfo {
        track: String,
    },
    /// List loaded project samples and missing references with per-track usage.
    ListProjectMedia,
    /// Set the native project media browser view.
    SetProjectMedia {
        #[arg(long)]
        query: Option<String>,
        #[arg(long, action=clap::ArgAction::Set)]
        open: Option<bool>,
        #[arg(long,value_parser=["list","grid"])]
        layout: Option<String>,
        #[arg(long)]
        scroll: Option<f32>,
    },
    /// Move the highlighted file in catalog order, auditioning when Auto-preview is on.
    BrowseProjectMedia {
        #[arg(value_parser=["next","previous"])]
        direction: String,
    },
    /// Open Used in, or return to the project media list when no key is given.
    InspectProjectMedia {
        key: Option<String>,
    },
    /// Audition one original sample, or stop the audition when no key is given.
    AuditionProjectMedia {
        key: Option<String>,
    },
    SetMediaAutoPreview {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    SetMediaTrackExpanded {
        track_id: String,
        #[arg(action=clap::ArgAction::Set)]
        expanded: bool,
    },
    /// Locate the song playhead when clicking a placement in Used in.
    SetMediaLocateRegion {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Select and reveal a region, optionally auditioning it or locating the playhead.
    RevealRegion {
        id: String,
        /// Range modes follow expanded tracks in the inspected sample's Used in list.
        #[arg(long, value_enum, default_value = "replace")]
        #[serde(default)]
        selection: RegionSelectionMode,
        #[arg(long)]
        #[serde(default)]
        audition: bool,
        #[arg(long)]
        #[serde(default)]
        locate: bool,
    },
    /// Read the visible track rows, time range and inspector contents.
    GetVisibleArrangement,
    /// Inspect a pending gesture or field edit. Returns null when idle.
    GetInteraction,
    /// Open the section inspector by stable section ID.
    InspectSection {
        id: String,
    },
    /// Display arrangement sections or video scenes in the marker row.
    SetMarkerSource {
        #[arg(value_parser=["sections","scenes"])]
        source: String,
    },
    /// List packed clips with region and track IDs. Filter by one-based lane or time.
    ListLanes {
        #[arg(long)]
        lane: Option<usize>,
        #[arg(long)]
        at: Option<f64>,
        #[arg(long)]
        start: Option<f64>,
        #[arg(long)]
        end: Option<f64>,
    },
    /// Restore normalized time start, visible span, and lane height in logical pixels.
    SetViewport {
        start: f32,
        span: f32,
        lane: f32,
    },
    /// Scroll to a one-based arrange row or an inspector offset in logical pixels.
    SetScroll {
        #[arg(long)]
        first_row: Option<usize>,
        #[arg(long)]
        inspector: Option<f32>,
    },
    /// Add dB to each selected region in one undo step.
    AdjustRegionGain {
        #[arg(long, allow_hyphen_values = true)]
        db: f32,
    },
    /// Mute or unmute each selected region independently of track mute and solo.
    SetRegionMute {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Set backwards playback of the placed interval on every selected region.
    SetRegionReverse {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Set the voice flag on every selected region.
    SetRegionVoice {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Set ducking on every selected region, preserving existing parameters.
    SetRegionDucking {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Set the fade shape on every selected region.
    SetRegionFadeCurve {
        #[arg(value_parser=["linear","equal_power","s_curve","exponential"])]
        curve: String,
    },
    /// Step, jump, or move to an adjacent marker.
    Navigate {
        #[arg(value_parser=["previous_frame","next_frame","back_second","forward_second","previous","next","previous_scene","next_scene","home","end"])]
        action: String,
    },
    /// Start a named musical section at one-based bar or timeline seconds. Leaves video scenes unchanged.
    CreateArrangementSection {
        name: String,
        #[arg(
            long,
            conflicts_with = "start_seconds",
            required_unless_present = "start_seconds"
        )]
        start_bar: Option<u32>,
        #[arg(long)]
        start_seconds: Option<f64>,
    },
    /// Select track headers by ID without changing the region selection.
    SelectTracks {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Delete selected tracks. For populated tracks confirm the total region count, including outside the cycle.
    DeleteSelectedTracks {
        #[arg(long)]
        confirm_regions: Option<usize>,
    },
    /// Move the selected tracks one row together, preserving gaps.
    MoveSelectedTracks {
        direction: TrackDirection,
    },
    /// Move an audio track by stable ID to its final one-based position.
    MoveTrack {
        id: String,
        position: usize,
    },
    /// Rename an arrangement track by ID.
    RenameTrack {
        id: String,
        name: String,
    },
    /// Rename a song section by ID.
    RenameSection {
        id: String,
        name: String,
    },
    /// Move a shared song boundary by the ID of the section starting there.
    MoveSectionBoundary {
        id: String,
        seconds: f64,
    },
    /// Mark a video scene and seek to its start.
    SetCycleScene {
        name: String,
    },
    /// Save quarter-note BPM and the numerator and denominator of the meter.
    SetGrid {
        /// Explicitly extend the song if fixed audio would overrun the new end.
        #[arg(long)]
        #[serde(default)]
        extend: bool,
        bpm: f64,
        numerator: u8,
        denominator: u8,
    },
    /// Set default_anchor, end_anchor, section_anchor (beats/time), or auto_match (on/off).
    SetTimeline {
        setting: String,
        value: String,
        #[arg(long)]
        section_id: Option<String>,
    },
    /// Set quarter-note tempo without changing the time signature.
    SetTempo {
        bpm: f64,
    },
    /// Set the time signature without changing tempo.
    SetMeter {
        numerator: u8,
        denominator: u8,
    },
    /// Choose time or bars_beats without changing any placement.
    SetRuler {
        #[arg(value_parser=["time","bars_beats"])]
        ruler: String,
    },
    /// Choose Off, Adaptive, Bar, Beat, 1/8, 1/16, 1/32, or "1/8 Triplet".
    SetSnap {
        division: String,
    },
    /// Use the current Snap grid when seeking with the Arrange pointer.
    SetSnapPlayhead {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Mark an exact half-open range in seconds.
    SetCycleRange {
        start: f64,
        end: f64,
        /// Set the Cycle toggle in the same operation. Omit to preserve it.
        #[arg(long)]
        enabled: Option<bool>,
    },
    /// Move the marked range to this start in seconds, preserving its duration.
    MoveCycle {
        seconds: f64,
        #[arg(long)]
        snap: bool,
    },
    /// Resize one edge of the marked range to this position in seconds.
    ResizeCycle {
        #[arg(value_parser=["in","out"])]
        edge: String,
        seconds: f64,
        #[arg(long)]
        snap: bool,
    },
    /// Mark whole bars. Both bar numbers are inclusive and one-based.
    SetCycleBars {
        first: u32,
        last: u32,
    },
    SetCycleSection {
        name: String,
    },
    /// Capture the marked Cycle range as editable regions on the project clipboard.
    CopyCycleRange,
    /// Select all regions on every track regardless of Cycle or viewport.
    SelectAllRegions,
    /// Select whole regions intersecting the marked Cycle on all tracks.
    SelectRegionsInCycle,
    /// Capture the current selection on the project clipboard without clipping.
    CopySelectedRegions,
    /// Duplicate whole selected regions immediately after the selection.
    DuplicateSelectedRegions,
    /// Remove selected placements from Arrange without removing project media.
    DeleteSelectedRegions,
    /// Place the captured range at the current exact transport position.
    PasteAtPlayhead,
    SetCycleToSelection,
    MarkIn,
    MarkOut,
    ClearCycle,
    SetCycleEnabled {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Seek immediately without changing play/pause or Cycle.
    Seek {
        #[arg(conflicts_with_all=["bar","beat","section","cycle_start"],required_unless_present_any=["bar","section","cycle_start"])]
        seconds: Option<f64>,
        #[arg(long, requires = "beat", conflicts_with = "section")]
        bar: Option<u64>,
        #[arg(long, requires = "bar")]
        beat: Option<u64>,
        #[arg(long)]
        section: Option<String>,
        /// Move to the marked Cycle start, including when Cycle is disabled.
        #[arg(long, conflicts_with_all=["bar","beat","section"])]
        #[serde(default)]
        cycle_start: bool,
    },
    /// Start or restart playback at the marked Cycle start without changing Cycle.
    PlayFromCycleStart,
    /// Locate or launch a song section by stable ID.
    LaunchSection {
        id: String,
    },
    /// Discard the queued launch.
    CancelSectionLaunch,
    /// Set the musical boundary for section launches while playing.
    SetSectionLaunchQuantization {
        #[arg(value_enum)]
        quantization: crate::SectionLaunchQuantization,
    },
    SetPlaying {
        #[arg(action=clap::ArgAction::Set)]
        playing: bool,
    },
    /// Select this track and its regions in Regions or Tracks, limited to overlaps when Cycle is enabled.
    SelectTrackRegions {
        track: String,
    },
    /// Replace the selection with these region IDs; no IDs clears it.
    SelectRegions {
        ids: Vec<String>,
    },
    /// Move the selected group using a selected anchor and a timeline target in seconds.
    MoveRegions {
        /// Leave the originals in place and select the copies.
        #[arg(long)]
        copy: bool,
        anchor: String,
        seconds: f64,
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        track_shift: isize,
        #[arg(long)]
        snap: bool,
    },
    /// List project region IDs, track IDs, sources and times, optionally by track.
    ListRegions {
        #[arg(long)]
        sample_key: Option<String>,
        #[arg(long)]
        track_id: Option<String>,
    },
    GetRegionProperties,
    /// Apply the current inspector row. Label must match the returned row.
    SetRegionProperty {
        index: usize,
        label: String,
        #[arg(default_value = "", allow_hyphen_values = true)]
        value: String,
    },
    SetRegionGain {
        #[arg(allow_hyphen_values = true)]
        db: f32,
    },
    Undo,
    Redo,
    /// Select Regions, Tracks, Stems, or Lanes.
    SetView {
        #[arg(value_parser=["regions","tracks","stems","lanes"])]
        view: String,
    },
    /// Select a one-based header row in the current view.
    SelectRow {
        row: usize,
    },
    SetFollow {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    SetExpand {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Show Sample Editor in the lower pane or close it.
    SetSampleEditorView {
        /// Set the shared lower split height in logical pixels.
        #[arg(long)]
        height: Option<u16>,
        /// Expand across the main workspace, or return to the split when it fits.
        #[arg(long)]
        expanded: Option<bool>,
        /// Focus one automation parameter without changing its value or points.
        #[arg(long)]
        parameter: Option<String>,
        /// Plug-in chain position, zero for the primary plug-in.
        #[arg(long, requires = "parameter")]
        stage: Option<usize>,
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
        /// Project asset ID. Omit to follow the Arrange selection.
        #[arg(long)]
        asset: Option<String>,
        /// Follow the current Sample Editor input.
        #[arg(long, conflicts_with = "asset")]
        editor: bool,
    },
    SetMixVisualizer {
        #[arg(long,value_parser=["strings","rings"])]
        style: Option<String>,
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Show or hide the Arrange overview strip without changing the upper preview.
    SetArrangeOverviewVisible {
        #[arg(action=clap::ArgAction::Set)]
        visible: bool,
    },
    /// Choose the Arrange overview source without changing its visibility.
    SetArrangeOverviewStyle {
        style: OverviewStyle,
    },
    SetNormalizeDisplay {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Show or hide the empty Agent pane.
    SetAgentPane {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Show or hide the left track headers in Arrange.
    SetTrackHeaders {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Show or hide the Arrange Inspector on the right.
    SetInspector {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Set panel sizes in logical pixels and the picture height as a window fraction.
    SetLayout {
        #[arg(long)]
        library_width: Option<f32>,
        #[arg(long)]
        header_width: Option<f32>,
        #[arg(long)]
        inspector_width: Option<f32>,
        #[arg(long)]
        picture_fraction: Option<f32>,
    },
    SetFullscreen {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    SetFocusView {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    SetControlsVisible {
        #[arg(action=clap::ArgAction::Set)]
        enabled: bool,
    },
    /// Change the timeline display without editing region duration or playback.
    Zoom {
        #[arg(value_enum)]
        action: ViewportAction,
    },

    /// Set the stereo track fader and balance independently of region edits.
    SetTrackMix {
        #[arg(long)]
        track_id: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        gain_db: Option<f32>,
        #[arg(long, allow_hyphen_values = true)]
        pan: Option<f32>,
    },
    /// Set output gain before the master limiter.
    SetMasterLevel {
        #[arg(allow_hyphen_values = true)]
        db: f32,
    },
    SetTrackState {
        /// When omitted, resolve the active track when the window handles this command.
        #[arg(long)]
        track_id: Option<String>,
        /// Apply to multiple tracks together, as comma-separated IDs.
        #[arg(long, conflicts_with = "track_id", value_delimiter = ',')]
        #[serde(default)]
        track_ids: Vec<String>,
        /// Target the selected Arrange headers together.
        #[arg(long,conflicts_with_all=["track_id","track_ids"])]
        #[serde(default)]
        selected: bool,
        #[command(flatten)]
        patch: TrackPatch,
    },
}

#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Request {
    token: String,
    #[serde(default)]
    session_id: Option<String>,
    request: SessionCommand,
}

pub(crate) type Reply = Result<Value, String>;
fn response_timeout(command: &SessionCommand) -> Duration {
    if matches!(
        command,
        SessionCommand::RollRegions { .. } | SessionCommand::RollTracks { .. }
    ) {
        Duration::from_secs(120)
    } else {
        TIMEOUT
    }
}
const TIMEOUT: Duration = Duration::from_secs(10);
const PREFIX: &str = ".fframes-session-";

fn io_error(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub(crate) struct Server {
    // The client uses this exclusive lock to distinguish stale files from live previews.
    _lock: File,
    _directory: TempDir,
    port: u16,
    stopping: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Server {
    pub fn start(
        dir: &Path,
        proxy: EventLoopProxy<PlayerEvent>,
        generation: u64,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(io_error)?;
        let token: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        let directory = tempfile::Builder::new()
            .prefix(&format!("{PREFIX}{}-", std::process::id()))
            .tempdir_in(dir)?;
        let lock = File::create(directory.path().join("live"))?;
        lock.lock()?;
        let mut file = NamedTempFile::new_in(directory.path())?;
        serde_json::to_writer(
            &mut file,
            &Endpoint {
                port,
                token: token.clone(),
            },
        )?;
        file.flush()?;
        file.persist(directory.path().join("endpoint.json"))?;
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let worker = thread::Builder::new()
            .name("preview-session".into())
            .spawn(move || {
                for connection in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(mut stream) = connection else { break };
                    let reply = serve(&mut stream, &token, &proxy, generation, &stop)
                        .unwrap_or_else(|e| Err(e.to_string()));
                    let _ = serde_json::to_writer(&mut stream, &reply);
                }
            })?;
        Ok(Self {
            _directory: directory,
            _lock: lock,
            port,
            stopping,
            worker: Some(worker),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn serve(
    stream: &mut TcpStream,
    token: &str,
    proxy: &EventLoopProxy<PlayerEvent>,
    generation: u64,
    stopping: &AtomicBool,
) -> io::Result<Reply> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = Vec::new();
    BufReader::new(&mut *stream)
        .take(2 * 1024 * 1024)
        .read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(io_error("Incomplete or oversized session request"));
    }
    let request: Request = serde_json::from_slice(&line)?;
    if request.token != token {
        return Err(io_error("Invalid session credential"));
    }
    let timeout = response_timeout(&request.request);
    let (reply, response) = mpsc::channel();
    proxy
        .send_event(PlayerEvent::Session(
            generation,
            request.session_id,
            request.request,
            reply,
        ))
        .map_err(|_| io_error("Preview closed"))?;
    // A structural edit can retire this server while the next request is queued.
    // The UI joins this worker before it can pump the next generation of events.
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match response.recv_timeout(remaining.min(Duration::from_millis(25))) {
            Ok(reply) => return Ok(reply),
            Err(mpsc::RecvTimeoutError::Timeout) if stopping.load(Ordering::Acquire) => {
                return Err(io_error("Project is reloading. Read get-project again."));
            }
            Err(mpsc::RecvTimeoutError::Timeout) if !remaining.is_zero() => continue,
            Err(e) => return Err(io_error(e)),
        }
    }
}

/// Send a command to an open preview for this project. Multiple previews require an explicit PID.
pub fn request(dir: &Path, pid: Option<u32>, command: SessionCommand) -> io::Result<Value> {
    request_bound(dir, pid, None, command)
}
pub fn request_bound(
    dir: &Path,
    pid: Option<u32>,
    session_id: Option<String>,
    command: SessionCommand,
) -> io::Result<Value> {
    let mut endpoints = Vec::new();
    for entry in dir.read_dir()? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix(PREFIX))
            .and_then(|s| s.split_once('-').map(|(id, _)| id))
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if pid.is_some_and(|p| p != id) {
            continue;
        }
        let endpoint = entry.path().join("endpoint.json");
        if !endpoint.is_file() {
            continue;
        }
        let file = match File::open(entry.path().join("live")) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        match file.try_lock_shared() {
            Ok(()) => continue,
            Err(std::fs::TryLockError::WouldBlock) => endpoints.push((id, endpoint)),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
    let [(_, path)] = endpoints.as_slice() else {
        return Err(io_error(if endpoints.is_empty() {
            "No running preview for this project".into()
        } else {
            format!(
                "Multiple previews are open. Specify --pid from {:?}",
                endpoints.iter().map(|(id, _)| id).collect::<Vec<_>>()
            )
        }));
    };
    let endpoint: Endpoint = serde_json::from_reader(File::open(path)?)?;
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port)),
        TIMEOUT,
    )?;
    stream.set_read_timeout(Some(response_timeout(&command) + Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    serde_json::to_writer(
        &mut stream,
        &Request {
            token: endpoint.token,
            session_id,
            request: command,
        },
    )?;
    stream.write_all(b"\n")?;
    let reply: Reply = serde_json::from_reader(BufReader::new(stream))?;
    reply.map_err(io_error)
}
