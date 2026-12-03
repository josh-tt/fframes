//! Editable edition of the Metro Contact demo. Assets and arrangement live beside the executable.
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Mutex, RwLock},
};

use fframes::*;
use fframes_skia_renderer::cli::SkiaRenderers;

const SECTION_NAMES: [&str; 11] = [
    "Arrival", "Pulse", "Groove", "Dub", "Pressure", "Tunnel", "Rebuild", "Return", "Peak",
    "Release", "Outro",
];

fn overview(project: &SampleArrangement) -> Vec<String> {
    use std::fmt::Write;
    project
        .tracks
        .iter()
        .enumerate()
        .map(|(row, lane)| {
            let mut path = String::new();
            for r in &lane.regions {
                let x = 214. + r.start * (960. / 360.);
                let w = (r.duration * (960. / 360.)).max(0.45);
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
    fn new(project: &SampleArrangement) -> Self {
        Self {
            paths: overview(project),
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

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[derive(Debug)]
struct Song {
    root: PathBuf,
    loaded: SampleArrangement,
    saved: Mutex<Vec<u8>>,
    overview: RwLock<Overview>,
}
impl Song {
    // Each open preview owns its selection, including when two windows show the same song.
    fn selection_file(&self) -> PathBuf {
        self.root
            .join(format!("Selected regions-{}.json", std::process::id()))
    }
}
impl Video for Song {
    const FPS: usize = 30;
    const WIDTH: usize = 1200;
    const HEIGHT: usize = 700;
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(360.)
    }
    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }
    fn sample_arrangement(&self) -> Option<&SampleArrangement> {
        Some(&self.loaded)
    }
    fn save_sample_arrangement(&self, project: &SampleArrangement) -> Result<(), String> {
        let path = self.root.join("Arrangement.json");
        let mut previous = self.saved.lock().unwrap();
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(".arrangement-lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        if fs::read(&path).map_err(|e| e.to_string())? != *previous {
            return Err(
                "Arrangement.json changed outside this preview. Reopen it before editing.".into(),
            );
        }
        let bytes = serde_json::to_vec_pretty(project).map_err(|e| e.to_string())?;
        atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
        *previous = bytes;
        *self.overview.write().unwrap() = Overview::new(project);
        Ok(())
    }
    fn region_selection_changed(&self, project: &SampleArrangement, ids: &BTreeSet<String>) {
        let mut regions = Vec::new();
        for track in &project.tracks {
            for region in track.regions.iter().filter(|r| ids.contains(&r.id)) {
                regions.push(serde_json::json!({
                    "region_id": region.id, "track_id": track.id, "track_name": track.name,
                    "source": region.sample, "mix": region.mix,
                    "start_seconds": region.start, "duration_seconds": region.duration
                }));
            }
        }
        let selection =
            serde_json::json!({ "preview_pid": std::process::id(), "regions": regions });
        let bytes = serde_json::to_vec_pretty(&selection).expect("serialize selection");
        if let Err(err) = atomic_write(&self.selection_file(), &bytes) {
            eprintln!("could not publish selection: {err}");
        }
    }
    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let overview = self.overview.read().unwrap();
        let grid = overview.grid;
        let timing = format!(
            "{} BPM   /   {}/{}   /   {} bars",
            grid.bpm,
            grid.numerator,
            grid.denominator,
            (360. / grid.bar() * 100.).round() / 100.
        );
        let rows = overview.track_names.iter().enumerate().map(|(i,name)| {
            let y=97.+i as f32*12.5;
            let label=format!("{:02}  {}",i+1,name);
            svgr!(<g><text x="28" y={y} font-size="11" fill="#d6e4df">{label}</text><path d={overview.paths[i].clone()} fill="#86c6a5"/></g>)
        }).collect::<Vec<_>>();

        let markers=overview.sections.iter().map(|s| {
            let x=214.+s.start*(960./360.);

            svgr!(<g><path d={format!("M{x} 64v624")} stroke="#44514f"/><text x={x+3.} y="76" font-size="12" fill="#d6e4df">{s.name.clone()}</text></g>)
        }).collect::<Vec<_>>();
        svgr!(<svg viewBox="0 0 1200 700" width="1200" height="700"><rect width="1200" height="700" fill="#14201f"/>
        <g font-family="Helvetica"><text x="28" y="42" fill="#f1eee6" font-size="29">"Metro Contact"</text>
        <text x="246" y="40" fill="#a2c2ba" font-size="17">{timing}</text>{rows}{markers}</g>
        <rect x={214.+frame.seconds()*(960./360.)} y="64" width="2" height="624" fill="#fff"/></svg>)
    }
}

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    use fframes::cli::clap::{self, CommandFactory, FromArgMatches, Subcommand};
    use fframes_native_player::session::SessionCommand;
    let session = SessionCommand::augment_subcommands(
        clap::Command::new("session")
            .about("Control an open Metro Contact preview")
            .subcommand_required(true)
            .arg(
                clap::Arg::new("pid")
                    .long("pid")
                    .global(true)
                    .value_parser(clap::value_parser!(u32)),
            ),
    );
    let matches = cli::Cli::<cli::NoArgs>::command()
        .subcommand(session)
        .get_matches();
    let root = std::env::current_exe()?.parent().unwrap().to_owned();
    if let Some(live) = matches.subcommand_matches("session") {
        let command = SessionCommand::from_arg_matches(live)?;
        let result = fframes_native_player::session::request(
            &root,
            live.get_one::<u32>("pid").copied(),
            command,
        )?;
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(ExitCode::SUCCESS);
    }
    let mut args = cli::Cli::<cli::NoArgs>::from_arg_matches(&matches)?;
    let bytes = fs::read(root.join("Arrangement.json"))?;
    let mut project: SampleArrangement = serde_json::from_slice(&bytes)?;
    project.music.get_or_insert_with(Default::default);
    if project.sections.is_empty() {
        project.sections = SECTION_NAMES
            .iter()
            .enumerate()
            .map(|(i, name)| ArrangementSection {
                id: format!("section-{}", i + 1),
                name: (*name).into(),
                start: i as f64 * 32.,
            })
            .collect();
    }
    project.validate()?;
    let preview = matches!(args.command, Some(cli::Command::Preview(_)));
    let sample_dir = root.join("Samples");
    let folder = if preview && !sample_dir.try_exists()? {
        None
    } else {
        Some(MediaDirectory::read_folder(sample_dir)?)
    };
    let media = folder
        .as_ref()
        .map(MediaDirectory::process_media_source)
        .transpose()?
        .unwrap_or_default();
    for lane in &project.tracks {
        for r in &lane.regions {
            let file = r.sample.as_str();
            if !preview && media.resolve_audio(file).is_none() {
                return Err(format!("missing sample {file}").into());
            }
        }
    }
    let song = Song {
        root,
        overview: RwLock::new(Overview::new(&project)),
        loaded: project,
        saved: Mutex::new(bytes),
    };
    // The editable song starts with an unmarked transport. Other video previews keep their default.
    if let Some(cli::Command::Preview(options)) = &mut args.command {
        options.no_loop = true;
    }
    if preview {
        song.region_selection_changed(&song.loaded, &BTreeSet::new());
    }
    let result = cli::new(
        &song,
        RenderOptions {
            media: Some(&media),
            load_system_fonts: true,
            audio_mix: AudioMixOptions {
                master_gain_db: 6.,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .args(args)
    .preview(|video, options, request| {
        fframes_native_player::cli_preview_with_musical_preferences(
            video,
            options,
            request,
            Some(&song.root),
            fframes_native_player::SectionLaunchQuantization::Bar,
            fframes::SnapDivision::Adaptive,
        )
    })
    .renderers(SkiaRenderers::default())
    .run();
    if preview {
        let _ = fs::remove_file(song.selection_file());
    }
    Ok(result)
}
