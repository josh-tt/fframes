//! Native editable project application.
use fframes::cli::clap::{self, Parser, Subcommand};
use fframes::*;
use fframes_native_player::{
    PlayerOptions, ProjectWindow, SectionLaunchQuantization,
    projects::{self, Shared, Workspace, document},
    session,
};
use std::{
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex, RwLock},
};
fn overview(project: &SampleArrangement, duration: f64) -> Vec<String> {
    use std::fmt::Write;
    project
        .tracks
        .iter()
        .enumerate()
        .map(|(row, lane)| {
            let mut path = String::new();
            for r in &lane.regions {
                let x = 214. + r.start * (960. / duration);
                let w = (r.duration * (960. / duration)).max(0.45);
                write!(
                    &mut path,
                    "M{x:.3} {}h{w:.3}v8h-{w:.3}z",
                    88. + row as f64 * 12.5
                )
                .unwrap();
            }
            path
        })
        .collect()
}

#[derive(Debug)]
struct Overview {
    paths: Vec<String>,
    grid: MusicalGrid,
    sections: Vec<ArrangementSection>,
    track_names: Vec<String>,
}

impl Overview {
    fn new(project: &SampleArrangement, duration: f64) -> Self {
        Self {
            paths: overview(project, duration),
            grid: project.music.unwrap_or_default(),
            sections: project.sections.clone(),
            track_names: project
                .tracks
                .iter()
                .map(|track| track.name.clone())
                .collect(),
        }
    }
}

#[derive(Debug)]
struct Song {
    title: String,
    seconds: f64,
    arr: Option<SampleArrangement>,
    overview: RwLock<Overview>,
    workspace: Shared,
}
impl Song {
    fn snapshot(w: &Shared) -> std::result::Result<(Self, Arc<ProjectAudioBank>, f32), String> {
        let state = w.lock().unwrap();
        let (title, seconds, arr, media, gain) = if let Some(s) = &state.current {
            (
                s.doc.title.clone(),
                s.doc.duration_seconds,
                Some(s.doc.translate(&s.doc.arrangement, false)?),
                s.media.clone(),
                s.doc.master_gain_db,
            )
        } else {
            (
                "Projects".into(),
                32.,
                None,
                Arc::new(Default::default()),
                0.,
            )
        };
        let overview = RwLock::new(Overview::new(
            arr.as_ref().unwrap_or(&Default::default()),
            seconds,
        ));
        Ok((
            Self {
                title,
                seconds,
                arr,
                overview,
                workspace: w.clone(),
            },
            media,
            gain,
        ))
    }
}
impl Video for Song {
    const FPS: usize = 30;
    const WIDTH: usize = 1200;
    const HEIGHT: usize = 700;
    fn duration(&self) -> Duration<'_> {
        Duration::Frames((self.seconds * 30.).ceil() as usize)
    }
    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }
    fn sample_arrangement(&self) -> Option<&SampleArrangement> {
        self.arr.as_ref()
    }
    fn save_sample_arrangement(&self, p: &SampleArrangement) -> std::result::Result<(), String> {
        self.workspace.lock().unwrap().save_runtime(p)?;
        *self.overview.write().unwrap() = Overview::new(p, self.seconds);
        Ok(())
    }
    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let overview = self.overview.read().unwrap();
        let grid = overview.grid;
        let timing = format!(
            "{} BPM   /   {}/{}   /   {} bars",
            grid.bpm,
            grid.numerator,
            grid.denominator,
            (self.seconds / grid.bar() * 100.).round() / 100.
        );
        let rows = overview.track_names.iter().enumerate().map(|(i,name)| {
            let y=97.+i as f32*12.5;
            let label=format!("{:02}  {}",i+1,name);
            svgr!(<g><text x="28" y={y} font-size="11" fill="#d6e4df">{label}</text><path d={overview.paths[i].clone()} fill="#86c6a5"/></g>)
        }).collect::<Vec<_>>();

        let markers=overview.sections.iter().map(|s| {
            let x=214.+s.start*(960./self.seconds);

            svgr!(<g><path d={format!("M{x} 64v624")} stroke="#44514f"/><text x={x+3.} y="76" font-size="12" fill="#d6e4df">{s.name.clone()}</text></g>)
        }).collect::<Vec<_>>();
        svgr!(<svg viewBox="0 0 1200 700" width="1200" height="700"><rect width="1200" height="700" fill="#14201f"/>
        <g font-family="Helvetica"><text x="28" y="42" fill="#f1eee6" font-size="29">{self.title.as_str()}</text>
        <text x="246" y="40" fill="#a2c2ba" font-size="17">{timing}</text>{rows}{markers}</g>
        <rect x={214.+frame.seconds()*(960./self.seconds as f32)} y="64" width="2" height="624" fill="#fff"/></svg>)
    }
}

#[derive(Parser)]
#[command(
    about = "Open, edit, and render portable fframes song projects",
    subcommand_precedence_over_arg = true
)]
struct Args {
    #[command(subcommand)]
    action: Option<Action>,
    /// Project.json or its containing folder
    document: Option<PathBuf>,
}
#[derive(Subcommand)]
enum Action {
    /// Convert a copy of the existing Metro Contact demo.
    MigrateMetro {
        source: PathBuf,
        destination: PathBuf,
    },
    /// Run the renderer CLI against an existing document, e.g. export PROJECT audio render mix.wav
    Export {
        document: PathBuf,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        args: Vec<std::ffi::OsString>,
    },
    /// Control one open project window. Obtain the document session ID with get-project first.
    Session {
        #[arg(long, global = true)]
        pid: Option<u32>,
        #[arg(long, global = true)]
        session_id: Option<String>,
        #[command(subcommand)]
        command: session::SessionCommand,
    },
}
#[cfg(target_os = "macos")]
fn register_edit_menu_defaults() {
    use objc2_foundation::{NSDictionary, NSNumber, NSUserDefaults, ns_string};

    let yes = NSNumber::numberWithBool(true);
    let no = NSNumber::numberWithBool(false);
    let defaults = NSDictionary::from_slices(
        &[
            ns_string!("NSAutoFillSystemInsertMenuEnabled"),
            ns_string!("NSDisabledDictationMenuItem"),
            ns_string!("NSDisabledCharacterPaletteMenuItem"),
        ],
        &[no.as_ref(), yes.as_ref(), yes.as_ref()],
    );
    // SAFETY: All keys and values are property-list strings and booleans.
    // The registration domain is process-local and is never written to disk.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

fn main() -> std::result::Result<ExitCode, Box<dyn std::error::Error>> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--internal-time-stretch-worker")) { fframes::time_stretch_worker()?; return Ok(ExitCode::SUCCESS); }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--internal-pitch-worker")) { fframes::pitch_worker()?; return Ok(ExitCode::SUCCESS); }
    let args = Args::parse();
    // AppKit caches the automatic Edit items during application initialization.
    #[cfg(target_os = "macos")]
    if args.action.is_none() {
        register_edit_menu_defaults();
    }
    let prefs = projects::preferences()?;
    if let Some(Action::Session {
        pid,
        session_id,
        command,
    }) = args.action
    {
        let response = session::request_bound(&prefs, pid, session_id, command)?;
        println!("{}", serde_json::to_string_pretty(&response)?);
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(Action::MigrateMetro {
        source,
        destination,
    }) = args.action
    {
        let s = document::migrate(&source, &destination)?;
        println!("{}", s.path.display());
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(Action::Export { document, args }) = args.action {
        let w = Arc::new(Mutex::new(Workspace::for_export(prefs.clone())?));
        let s = document::Loaded::open(&document)?;
        for r in s.doc.arrangement.tracks.iter().flat_map(|t| &t.regions) {
            let a = s.doc.assets.iter().find(|a| a.id == r.sample).unwrap();
            if s.media.get(&a.name).is_none() {
                return Err(format!("Missing sample {}", a.name).into());
            }
        }
        w.lock().unwrap().current = Some(s);
        let (song, media, gain) = Song::snapshot(&w)?;
        let cli =
            cli::Cli::<cli::NoArgs>::try_parse_from(std::iter::once("export".into()).chain(args))?;
        return Ok(fframes::cli::new(
            &song,
            RenderOptions {
                media: Some(media.as_ref()),
                load_system_fonts: true,
                audio_mix: AudioMixOptions {
                    master_gain_db: gain,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .args(cli)
        .renderers(fframes_skia_renderer::cli::SkiaRenderers::default())
        .run());
    }
    std::fs::create_dir_all(&prefs)?;
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(prefs.join("application.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            let info =
                session::request_bound(&prefs, None, None, session::SessionCommand::GetProject)?;
            let token = info["session_id"]
                .as_str()
                .ok_or("Missing document session")?
                .to_owned();
            let command = if let Some(path) = args.document {
                session::SessionCommand::OpenProject {
                    path: path.canonicalize()?,
                }
            } else {
                session::SessionCommand::SetFileMenu { open: true }
            };
            session::request_bound(&prefs, None, Some(token), command)?;
            return Ok(ExitCode::SUCCESS);
        }
        Err(e) => return Err(e.into()),
    }
    let w = Arc::new(Mutex::new(Workspace::new(prefs.clone())?));
    if let Some(path) = args.document {
        w.lock().unwrap().open(document::Loaded::open(&path)?)?;
    }
    let mut window = ProjectWindow::new()?;
    loop {
        w.lock().unwrap().begin_generation();
        let (song, media, gain) = Song::snapshot(&w)?;
        window.play(
            &song,
            &PlayerOptions {
                title: &song.title,
                session_dir: Some(&prefs),
                media: Some(media.as_ref()),
                load_system_fonts: true,
                autoplay: false,
                looping: false,
                initial_snap: SnapDivision::Adaptive,
                section_launch_quantization: SectionLaunchQuantization::Bar,
                audio_mix: AudioMixOptions {
                    master_gain_db: gain,
                    ..Default::default()
                },
                ..Default::default()
            },
            Some(w.clone()),
        )?;
        if !w.lock().unwrap().needs_reload() {
            w.lock().unwrap().shutdown_analysis();
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}
