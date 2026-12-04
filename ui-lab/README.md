# fframes UI lab

Use this standalone React and Vite workspace to try layouts and controls before changing the native player or its Agent sidebar. The mockups run locally, use fixture data, and have no player session or provider connection.

## Run

From this folder, run `npm ci`, then `npm run dev`. For the review URL used during development, run `npm run dev -- --host 127.0.0.1 --port 51784 --strictPort`. Use `npm run build` to type-check the catalog and build the gallery.

## Design baseline

The shadcn CLI initialized this workspace with preset `b27GcrRo`, the Base UI implementation, Vite and pointer cursors. It then installed the full built-in component catalog with `shadcn add --all`. The generated configuration is in `components.json`. The theme, dark-mode variant and bundled Inter font import are in `src/index.css`. The component source lives in `src/components/ui/`. Lucide supplies the icons.

Start new mockups by composing these components in `src/App.tsx` or a sibling demo module. Use the provided size and variant props and semantic theme colors. Keep mock state local. Native Skia controls need their own implementation if a design is adopted there.

The preset can be inspected with `npx shadcn preset decode b27GcrRo`. Applying a preset again can rewrite generated components, so review the diff when upgrading. The catalog covers reusable components. Example applications, third-party registries and hosted services are separate.

Registry components come from shadcn/ui under the MIT license (LICENSE-shadcn). Dependencies retain their own licenses. The Inter package includes its font license.
