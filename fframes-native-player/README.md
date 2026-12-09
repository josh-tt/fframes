# Native player

Start with [Portable song projects](PROJECTS.md) to build and open the player, create a song, or work with project media. The [timeline guide](TIMELINE.md) covers arranging, playback and editor controls.

## What works today

| To find out… | Read |
| --- | --- |
| How do I adjust a whole track or the master output? | [Track and master levels](TIMELINE.md#track-and-master-levels) |
| Which commands can I run against the open player? | [AI command reference](AI_COMMANDS.md) and the executable’s `session --help` |
| Which of those commands can the in-app Agent call? | [Plan and Edit access by command](AGENT_TOOL_AUDIT.md). The mode columns show current tools. The disposition and notes also record proposed changes. |
| How do I see estimated notes and chords? | [Harmonic analysis](TIMELINE.md#harmonic-analysis) |
| What can I learn about a sample? | [Analysis measurements](FLUCOMA.md) and [inspecting a library sound](LIBRARY_INSPECTION.md) |
| How can I find related sounds or work with a dataset? | [Library matches](LIBRARY_MATCHES.md) and [corpus tools](CORPUS_TOOLS.md) |
| How do I layer sounds or replace loops by rhythm? | [Layer preferences, rhythm matching and Roll](RHYTHM_MATCHING_PLAN.md) |
| What can the Sample Editor do to audio? | [Audio processing jobs](AUDIO_PROCESSING.md) |
| How do regions follow tempo or keep their pitch? | [Time, Beats and loop matching](TIMELINE_TIMEBASE_PLAN.md) |

## Plans and deferred work

- [Derived tags and CLAP auto-tagging](DERIVED_TAGS_PLAN.md) covers vocabulary research, validation, search, matching, Roll and future Corpus integration.

- [Release licensing checklist](licensing-check-todo.md) tracks Pedalboard, FFmpeg and x264 before distributing the player.

- The [Agent access rollout](AGENT_ACCESS_PLAN.md) tracks the four batches for extending Plan and Edit.

- [Automatic library analysis](LIBRARY_ANALYSIS_PLAN.md) is a completed plan with verification evidence.
- The [FluCoMa access plan](FLUCOMA_ACCESS_PLAN.md) records the phased design. Use the feature guides above to check which operations shipped.
- [Native plug-in host plan](NATIVE_PLUGIN_HOST_PLAN.md) builds on the separate [track mixer plan](TRACK_MIXER_PLAN.md) and covers track plug-in chains, region automation and latency compensation.
- [Offline plug-in hosting](OFFLINE_PLUGIN_HOST_PLAN.md) covers effect and synth previews, editable MIDI and automation, and the Absynth acceptance test.
- [Library search TODO](LIBRARY_TODO.md) tracks deferred scale and long-file work. [Audio ideas](AUDIO_IDEAS.md) collects possibilities for later discussion.

For command changes, follow the [catalog workflow](../AGENTS.md#live-ai-access-to-native-preview-controls). Edit the [TOML source](AGENT_TOOL_AUDIT.toml) and regenerate the access guide.
