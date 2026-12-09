# Agent sidebar components

The sidebar builds directly from the Base Rhea component sources and neutral theme in the repository’s ui-lab (shadcn preset b27GcrRo). Both use Inter. The native bundle embeds the font locally, including the script-specific subsets supplied by Fontsource. See LICENSE-shadcn and LICENSE-Inter. Only the imported React components enter the native bundle. Building the sidebar does not require installing the UI lab dependencies.

The [Base AI Elements recipes](https://ui.shadcn.com/docs/ai-elements/base/prompt-input) compose these shared primitives. Message and Bubble render turns. Input Group provides the composer, with Dropdown Menu for references and Popover for the editable provider and model form. Trace presents queue entries, targets, activity, and plans. Marker and Button expose the existing turn undo. Activity contains public event descriptions. No provider reasoning or new tool events are synthesized.

Rust still owns persisted turns, reference resolution, provider invocation, queue operations and undo. Streamdown renders replies with the existing restrictions on links and external resources. Fenced code uses the registry Code Block with numbered lines and copy. No AI SDK transport or hosted UI is required.

Run npm ci, npm run build and npm test here after frontend edits. Commit bundle.html for offline native builds.

For sidebar UI changes, check the official shadcn Base demo and its source first.
Use the shared Rhea registry components and follow the demo layout. Sample cards
follow the [inline citation demo](https://ui.shadcn.com/docs/ai-elements/base/inline-citation)
and [tooltip demo](https://ui.shadcn.com/docs/components/base/tooltip), with
click-to-pin and explicit audio actions specific to the editor.

The separate Libraries entry embeds React and TanStack Virtual (MIT) in libraries.html. Rust sends the visible range and a few extra rows for scrolling. The [shadcn Scroll Area](https://ui.shadcn.com/docs/components/base/scroll-area) provides styled scrolling; [TanStack Virtual](https://tanstack.com/virtual/latest/docs/introduction) supplies list virtualization. Libraries uses the browser scroll container and does not load the Agent transcript.
