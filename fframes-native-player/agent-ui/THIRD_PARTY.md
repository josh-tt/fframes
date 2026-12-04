# Agent sidebar components

The sidebar embeds the shadcn/ui Base Nova registry sources in `src/ui`. Each file comes from `https://ui.shadcn.com/r/styles/base-nova/<name>.json`. Local substitutions resolve registry imports, the standard clsx/tailwind-merge helper, and the Lucide icon choice. See LICENSE-shadcn. Tailwind compiles the registry classes into the offline bundle.

The [Base AI Elements recipes](https://ui.shadcn.com/docs/ai-elements/base/prompt-input) compose these shared primitives. Message and Bubble render turns. Input Group provides the composer, with Dropdown Menu for references and Popover for the editable provider and model form. Trace presents queue entries, targets, activity, and plans. Marker and Button expose the existing turn undo. Activity contains public event descriptions. No provider reasoning or new tool events are synthesized.

Rust still owns persisted turns, reference resolution, provider invocation, queue operations and undo. Streamdown renders replies with the existing restrictions on links and external resources. Fenced code uses the registry Code Block with numbered lines and copy. No AI SDK transport or hosted UI is required.

Run npm ci, npm run build and npm test here after frontend edits. Commit bundle.html for offline native builds.
