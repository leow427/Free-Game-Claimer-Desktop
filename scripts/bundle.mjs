// Builds dist/epic.js (the claim bundle), dist/epic-capture.js (upstream's capture mode, for `fgcd claim --dry-run`)
// and dist/epic-constants.json (upstream's values the Rust side uses) from upstream/wxt-dev-wxt and page/. Run: npm run bundle.
import * as esbuild from "esbuild";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const upstream = path.join(root, "upstream", "wxt-dev-wxt");
const dist = path.join(root, "dist");

// What WXT would provide, replaced by fgcd's own modules. Any other import that upstream's files add fails the build.
const STAND_INS = {
    "wxt/browser": "page/browser.ts",
    "wxt/utils/define-content-script": "page/define-content-script.ts",
    "#imports": "page/storage.ts",
    react: "page/react-unused.ts",
};

const standIns = {
    name: "fgcd-stand-ins",
    setup(build) {
        build.onResolve({ filter: /^(wxt\/browser|wxt\/utils\/define-content-script|#imports|react)$/ }, (args) => ({
            path: path.join(root, STAND_INS[args.path]),
        }));
    },
};

const BANNER = `// Free Game Claimer Desktop: page bundle built by scripts/bundle.mjs. GPL-3.0.
// Contains upstream/wxt-dev-wxt (Free Game Claimer by spin311, GPL-3.0); source: https://github.com/spin311/epic-free-games-claim`;

async function bundle(mode, file) {
    await esbuild.build({
        entryPoints: [path.join(root, "page", "main.ts")],
        outfile: path.join(dist, file),
        bundle: true,
        format: "iife",
        target: "es2022",
        alias: { "@": upstream },
        plugins: [standIns],
        // Upstream's tsconfig.json extends one `wxt prepare` generates; the `@/` alias above is all it adds here.
        tsconfigRaw: {},
        // As WXT sets it: "capture" only for upstream's `npm run build:capture`.
        define: { "import.meta.env.MODE": JSON.stringify(mode) },
        banner: { js: BANNER },
        logLevel: "warning",
    });
}

// Upstream's values the Rust side needs, read from upstream's own modules so they follow it.
async function writeConstants() {
    const built = await esbuild.build({
        stdin: {
            contents: `
                export * from "@/entrypoints/utils/claimPacing.ts";
                export { HEALTH_PROBLEMS, HEALTH_DETAIL_KEYS } from "@/entrypoints/utils/health.ts";
                export { EPIC_PRODUCT_BASE, EPIC_FREE_GAMES_URL } from "@/entrypoints/utils/epicGames.ts";
                export { Platforms } from "@/entrypoints/enums/platforms.ts";`,
            resolveDir: root,
            loader: "ts",
        },
        bundle: true,
        format: "esm",
        write: false,
        alias: { "@": upstream },
        plugins: [standIns],
        tsconfigRaw: {},
        logLevel: "warning",
    });
    const upstreamModule = await import(`data:text/javascript;base64,${Buffer.from(built.outputFiles[0].text).toString("base64")}`);
    const constants = {
        tab_max_wait_ms: upstreamModule.EPIC_CLAIM_TAB_MAX_WAIT_MS,
        pause_min_ms: upstreamModule.EPIC_CLAIM_PAUSE_MIN_MS,
        pause_max_ms: upstreamModule.EPIC_CLAIM_PAUSE_MAX_MS,
        tab_spacing_ms: upstreamModule.CLAIM_TAB_SPACING_MS,
        health_problems: upstreamModule.HEALTH_PROBLEMS,
        health_detail_keys: upstreamModule.HEALTH_DETAIL_KEYS,
        epic_product_base: upstreamModule.EPIC_PRODUCT_BASE,
        epic_free_games_url: upstreamModule.EPIC_FREE_GAMES_URL,
        epic_platform: upstreamModule.Platforms.Epic,
    };
    for (const [name, value] of Object.entries(constants)) {
        if (value === undefined) throw new Error(`upstream no longer exports what ${name} is read from`);
    }
    await writeFile(path.join(dist, "epic-constants.json"), `${JSON.stringify(constants, null, 2)}\n`);
}

await mkdir(dist, { recursive: true });
await bundle("production", "epic.js");
await bundle("capture", "epic-capture.js");
await writeConstants();
console.log("wrote dist/epic.js, dist/epic-capture.js and dist/epic-constants.json");
