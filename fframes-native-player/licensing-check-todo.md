# Licensing checks before distributing the native player

**Status: open.** This checklist assumes we want to sell a closed-source player. Private development and test renders can continue. Selling software is permitted under the GPL. The release question is which components we distribute together and what rights and source we must provide to recipients. The repository’s [MIT license](../LICENSE.txt) does not replace dependency licenses.

## Pedalboard and the offline plug-in helper

The [Rust launcher](src/projects/processing/plugins.rs) embeds [our Python worker](src/projects/processing/pedalboard_worker.py) and starts a separate interpreter. The worker imports Spotify’s GPLv3 Pedalboard. The app exchanges render requests, WAV files and plug-in state with the worker. A rendered WAV does not ordinarily inherit the renderer’s license. The terms for any third-party sounds used in it still apply.

- [ ] Inventory what the installer ships, what it downloads, what the user supplies and what our worker imports. Record exact versions and licenses, including JUCE and Pedalboard’s other compiled dependencies. Buying JUCE alone would not relicense Pedalboard.
- [ ] If retaining Pedalboard in the distributed product, have licensing counsel review the worker, protocol and installer. Separate processes can be independent works. Process separation or asking users to install the dependency separately does not by itself establish that. If approved, record the basis and fulfill the applicable license, notice and corresponding-source obligations.
- [ ] Otherwise keep Pedalboard for internal tests and replace the shipping renderer. One candidate is a native host using the MIT-licensed VST 3.8 SDK on Mac and Windows. Add native Audio Unit hosting on Mac if AU-only plug-ins matter. Verify licenses of the exact SDK and bindings selected. DawDreamer is also GPLv3 and does not resolve this issue.
- [ ] Exercise the replacement on a clean machine without Python or Pedalboard. Test existing recipes, plug-in state, MIDI, automation, audition, apply, undo and reopen. Account for Pedalboard’s built-in effects such as reverb as well as externally installed plug-ins. A similar effect may sound different.

References include [Spotify’s license and dependency list](https://github.com/spotify/pedalboard#license), [GPLv3 distribution terms](https://opensource.org/license/gpl-3-0), [GNU guidance on separate programs](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation), [GNU guidance on output](https://www.gnu.org/licenses/gpl-faq.html#GPLOutput) and [Steinberg’s VST3 SDK](https://github.com/steinbergmedia/vst3sdk).

## FFmpeg and x264

FFmpeg defaults to LGPL 2.1 or later. Enabling GPL components makes that FFmpeg build GPL. The [player manifest](../examples/signal-lab/Cargo.toml) requests H.264 and GPL features on non-Windows native targets. The [media manifest](../fframes-media/Cargo.toml) maps these to x264 and FFmpeg’s GPL build option. The Mac development executable inspected during this review linked Homebrew’s libx264. That observation does not establish what a Windows installer or future Mac build contains.

- [ ] For a proprietary release, prepare an LGPL-only FFmpeg build without GPL or nonfree options or libx264. Record its configure flags and enabled dependencies. Check prebuilt or system libraries as well as builds from source.
- [ ] Follow [FFmpeg’s compliance checklist](https://ffmpeg.org/legal.html) for the chosen linking and packaging model. Its recommended route includes dynamic linking, notices and access to the exact corresponding FFmpeg source and build information.
- [ ] Inspect the final Mac and Windows packages for bundled, statically linked and dynamically loaded libraries. Verify on clean machines that the player does not depend on Homebrew or a developer installation.
- [ ] Test import, playback and WAV rendering without x264. If H.264 video export is required, choose and test a release encoder and review applicable codec patent terms separately from the software licenses.

## Release sign-off

- [ ] Record the decision for each dependency, package version, platform, build configuration, shipped notices and source location. Review any unresolved distribution questions with licensing counsel before publishing installers. Recheck when dependencies or packaging change.

## Native time stretching

- [ ] Include the [binding, Stretch and Linear notices](../fframes/SIGNALSMITH_LICENSES.md) in distributed builds. Recheck these notices whenever the pinned dependency changes.
