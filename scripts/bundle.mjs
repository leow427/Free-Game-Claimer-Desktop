// Builds dist/ from upstream/wxt-dev-wxt and page/ (npm run bundle):
//   background.js       upstream's background.ts for Lootnap's own hidden page
//   content.js          upstream's content scripts for store pages
//   content-capture.js  the same in upstream's capture mode, for `lootnap claim --dry-run`
//   frame.js            the content scripts upstream runs inside a page's frames
//   window.js, .css     upstream's popup for Lootnap's main window
//   web.js, .css        the same as a web page, for Lootnap's container
//   computer.js         what the main window needs besides on a computer that is connected to a server
//   store.js            a store's window there, with web.css
//   logo.svg            Lootnap's icon without the margin a Dock icon has, for that window
//   schedule.js         upstream's alarm rules, loaded by that window when the schedule changes
//   upstream.json       upstream's values the Rust side uses
import * as esbuild from "esbuild";
import { mkdir, readFile, readdir, rm, utimes, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const startedAt = new Date();
const root = fileURLToPath(new URL("..", import.meta.url));
const upstream = path.join(root, "upstream", "wxt-dev-wxt");
const dist = path.join(root, "dist");
const { version } = JSON.parse(await readFile(path.join(upstream, "package.json"), "utf8"));

// What WXT would provide, replaced by lootnap's own modules. Any other import that upstream's files add fails the build.
const CONTENT_STAND_INS = {
    "wxt/browser": "page/browser.ts",
    "wxt/utils/define-content-script": "page/wxt.ts",
    "wxt/utils/define-unlisted-script": "page/wxt.ts",
    "#imports": "page/storage.ts",
    react: "page/react-unused.ts",
};
const BACKGROUND_STAND_INS = {
    ...CONTENT_STAND_INS,
    "wxt/browser": "page/background-browser.ts",
    "#imports": "page/background-storage.ts",
};
const WINDOW_STAND_INS = {
    "wxt/browser": "page/window-browser.ts",
    "wxt/utils/define-content-script": "page/wxt.ts",
    "#imports": "page/window-storage.ts",
    // React's API in a fraction of its size.
    react: "node_modules/preact/compat/dist/compat.mjs",
};

const standIns = (modules) => ({
    name: "lootnap-stand-ins",
    setup(build) {
        build.onResolve({ filter: /^(wxt\/browser|wxt\/utils\/define-(?:content|unlisted)-script|#imports|react)$/ }, (args) => ({
            path: path.join(root, modules[args.path]),
        }));
    },
});

// Changes a file of upstream's on its way into the window. It has to be there, or the change would be lost without a word.
function change(build, name, edit) {
    let isIn = false;
    build.onLoad({ filter: new RegExp(`[\\\\/]${name.replace(".", "\\.")}$`) }, async ({ path: file }) => {
        isIn = true;
        return { contents: edit(await readFile(file, "utf8"), file), loader: path.extname(file).slice(1) };
    });
    build.onEnd(({ errors }) => {
        if (!isIn && errors.length === 0) throw new Error(`upstream's popup no longer has ${name}, which Lootnap changes`);
    });
}

const reportForm = path.join(root, "page", "window-report.tsx");

// Upstream's header gets the one text of its popup that is not in its catalog, and a button for a bug report beside Donate.
const windowHeader = {
    name: "lootnap-window-header",
    setup(build) {
        change(build, "PopupHeader.tsx", (text, file) => {
            const titled = replaceOnce(text, "<h1>Free Game Claimer</h1>", "<h1>Lootnap</h1>", file);
            const contents = replaceOnce(titled, "{showSponsor && (", "<ReportButton/>{showSponsor && (", file);
            return `import { ReportButton } from ${JSON.stringify(reportForm)};\n${contents}`;
        });
    },
};

// Lootnap never asks for a donation; the header's Donate button is enough. So no card from a number of claimed games on, and no
// Donate in "What's new", which would take the place of that button.
const noAsking = {
    name: "lootnap-no-asking",
    setup(build) {
        change(build, "sponsorPrompt.ts", (text, file) =>
            replaceOnce(text, "SPONSOR_PROMPT_MIN_CLAIMED = 10;", "SPONSOR_PROMPT_MIN_CLAIMED = Infinity;", file));
    },
};

// Upstream's ways to report a problem open Lootnap's form, which takes the diagnostics from the file it stands in for.
const problemReport = {
    name: "lootnap-problem-report",
    setup(build) {
        build.onResolve({ filter: /[\\/]problemReport(\.ts)?$/ }, ({ importer }) => (importer === reportForm ? undefined : { path: reportForm }));
        build.onEnd(({ metafile }) => {
            const opensForm = ({ imports }) => imports.some(({ path: file }) => path.resolve(file) === reportForm);
            for (const name of ["Footer.tsx", "HealthStatus.tsx"]) {
                const isIn = Object.entries(metafile.inputs).some(([file, input]) => path.basename(file) === name && opensForm(input));
                if (!isIn) throw new Error(`upstream's ${name} no longer reports a problem through problemReport.ts, so its way to the bug report form is lost`);
            }
        });
    },
};

// "Try again" in a warning is never grey. In the extension the tab with the captcha is there to go on in while a run goes on. In Lootnap it may
// be hidden, and this button is what shows it (`retry` in src/window.rs). So Fab's captcha gets one as well: upstream's text for it names the
// button, but only Epic has it there.
const retryAnytime = {
    name: "lootnap-retry-anytime",
    setup(build) {
        change(build, "HealthStatus.tsx", (text, file) => {
            const anytime = replaceOnce(text, " onClick={retry} disabled={isClaiming}>", " onClick={retry}>", file);
            const named = replaceOnce(anytime, 'action: "retryEpicClaim" }', 'action: "retryEpicClaim", data: { platform } }', file);
            const isFabs = '!listOnly && platform === Platforms.Fab && problem.problem === "captcha"';
            return replaceOnce(named, "canRetryClaim(platform, problem.problem, listOnly);", `canRetryClaim(platform, problem.problem, listOnly) || ${isFabs};`, file);
        });
    },
};

// Upstream's settings get Lootnap's own switch, above this one of theirs.
const startAtLogin = {
    name: "lootnap-start-at-login",
    setup(build) {
        const standIn = path.join(root, "page", "window-start-at-login.tsx");
        build.onResolve({ filter: /[\\/]ListOnlySwitch\.tsx$/ }, ({ importer }) => (importer === standIn ? undefined : { path: standIn }));
        build.onEnd(({ metafile }) => {
            const isIn = Object.keys(metafile.inputs).some((file) => path.resolve(file) === standIn);
            if (!isIn) throw new Error("upstream's settings no longer have ListOnlySwitch.tsx, so Start at login has no place");
        });
    },
};

// A store's row says "Checking…" while the store is asked whether the user is still signed in.
const loginStatus = {
    name: "lootnap-login-status",
    setup(build) {
        const standIn = path.join(root, "page", "window-login-status.tsx");
        build.onResolve({ filter: /[\\/]LoginStatus\.tsx$/ }, ({ importer }) => (importer === standIn ? undefined : { path: standIn }));
        build.onEnd(({ metafile }) => {
            const isIn = Object.keys(metafile.inputs).some((file) => path.resolve(file) === standIn);
            if (!isIn) throw new Error("upstream's settings no longer have LoginStatus.tsx, so an old sign-in would show as a new one");
        });
    },
};

// "What's new" after an update is Lootnap's. In the background too, which stores that a new user has seen it.
const whatsNew = {
    name: "lootnap-whats-new",
    setup(build) {
        const standIn = path.join(root, "page", "whats-new.ts");
        build.onResolve({ filter: /[\\/]whatsNew(\.ts)?$/ }, ({ importer }) => (importer === standIn ? undefined : { path: standIn }));
        build.onEnd(({ metafile }) => {
            const isIn = Object.keys(metafile.inputs).some((file) => path.resolve(file) === standIn);
            if (!isIn) throw new Error("upstream no longer has whatsNew.ts, so nobody would hear what is new in Lootnap");
        });
    },
};

// Upstream's settings get one more group, the last: Lootnap's own, for a server.
const serverSettings = {
    name: "lootnap-server-settings",
    setup(build) {
        change(build, "Settings.tsx", (text, file) => {
            const last = "<PrimeGamingSettings/>";
            const contents = replaceOnce(text, last, `${last}</section><section className="group"><ServerSettings/>`, file);
            return `import { ServerSettings } from ${JSON.stringify(path.join(root, "page", "window-server.tsx"))};\n${contents}`;
        });
    },
};

// On a server's page the hour of "Every day at" is one of the server's clock: for upstream's time of the next check, and for the reader.
const serverTime = {
    name: "lootnap-server-time",
    setup(build) {
        change(build, "scheduling.ts", (text, file) => {
            const byHour = replaceOnce(text, "now.getHours() >= claimHour", "serverHour(now) >= claimHour", file);
            const days = "new Date(date1).toDateString() !== new Date(date2).toDateString()";
            const contents = replaceOnce(byHour, days, "serverDay(new Date(date1)) !== serverDay(new Date(date2))", file);
            return `import { serverDay, serverHour } from ${JSON.stringify(path.join(root, "page", "server-time.ts"))};\n${contents}`;
        });
        const standIn = path.join(root, "page", "web-settings.tsx");
        build.onResolve({ filter: /[\\/]FrequencySelect\.tsx$/ }, ({ importer }) => (importer === standIn ? undefined : { path: standIn }));
        build.onEnd(({ metafile }) => {
            const isIn = Object.keys(metafile.inputs).some((file) => path.resolve(file) === standIn);
            if (!isIn) throw new Error("upstream's settings no longer have FrequencySelect.tsx, so a server's page cannot say whose clock the hour is of");
        });
    },
};

// In the container upstream's note on stores that are signed out becomes the page's menu, which has them and more.
const webMenu = {
    name: "lootnap-web-menu",
    setup(build) {
        const standIn = path.join(root, "page", "web-menu.tsx");
        build.onResolve({ filter: /[\\/]SignInNotice\.tsx$/ }, () => ({ path: standIn }));
        build.onEnd(({ metafile }) => {
            const isIn = Object.keys(metafile.inputs).some((file) => path.resolve(file) === standIn);
            if (!isIn) throw new Error("upstream's popup no longer has SignInNotice.tsx, so the container's page has no place for its menu");
        });
    },
};

function replaceOnce(text, from, to, file) {
    if (text.split(from).length !== 2) throw new Error(`${file} no longer has ${from} once`);
    return text.replace(from, to);
}

const BANNER = `// Lootnap: page bundle built by scripts/bundle.mjs. GPL-3.0.
// Contains upstream/wxt-dev-wxt (Free Game Claimer by spin311, GPL-3.0); source: https://github.com/spin311/epic-free-games-claim`;

const options = (modules, mode = "production") => ({
    bundle: true,
    target: "es2022",
    alias: { "@": upstream },
    plugins: [standIns(modules)],
    // WXT's auto-imports: upstream's files use these without importing them.
    inject: ["page/wxt.ts", modules["wxt/browser"]].map((file) => path.join(root, file)),
    // Upstream's tsconfig.json extends one `wxt prepare` generates; the `@/` alias above is all it adds here.
    tsconfigRaw: {},
    // As WXT sets them: "capture" only for upstream's `npm run build:capture`.
    define: {
        "import.meta.env.MODE": JSON.stringify(mode),
        "import.meta.env.FIREFOX": "false",
        "import.meta.env.SAFARI": "false",
        "import.meta.env.UPSTREAM_VERSION": JSON.stringify(version),
    },
    logLevel: "warning",
    // One that is missing above would only fail while the page runs.
    logOverride: { "empty-import-meta": "error" },
});

const bundle = (entry, file, modules, mode, extra = {}) =>
    esbuild.build({
        ...options(modules, mode),
        entryPoints: [path.join(root, "page", entry)],
        outfile: path.join(dist, file),
        format: "iife",
        metafile: true,
        banner: { js: BANNER },
        ...extra,
    });

// The content scripts among these names in upstream's entrypoints/, by id. WXT takes <id>.content.ts, a directory
// <id>.content/ and either without the id.
const SCRIPT_NAME = /^(?:(.+)\.)?content(?:\.[jt]sx?)?$/;
const scriptIds = (names) => [...new Set(names.map((name) => name.match(SCRIPT_NAME)).filter(Boolean).map(([, id = "content"]) => id))];

function checkScripts(where, listed, expected) {
    const [has, needs] = [listed, expected].map((ids) => ids.sort().join(", "));
    if (has !== needs) throw new Error(`${where} runs the content scripts ${has}; upstream has ${needs}`);
}

// A call to a part of the extension API that a stand-in lacks would fail only while the page runs.
async function checkBrowserCalls(file, standIn, browser) {
    const source = await readFile(path.join(dist, file), "utf8");
    checkCalls(file, standIn, source, (area, member) => browser[area]?.[member] !== undefined);
}

function checkCalls(file, standIn, source, has) {
    const calls = new Set(Array.from(source.matchAll(/\bbrowser\.(\w+)\??\.(\w+)/g), ([, area, member]) => `${area}.${member}`));
    if (calls.size === 0) throw new Error(`found no browser calls in dist/${file}`);
    const missing = [...calls].filter((name) => !has(...name.split(".")));
    if (missing.length > 0) throw new Error(`${standIn} has no ${missing.join(", ")}, which upstream now uses`);
}

// The same for WXT's storage.
async function checkStorageCalls(file, standIn, storage) {
    const source = await readFile(path.join(dist, file), "utf8");
    const missing = Array.from(source.matchAll(/\bstorage\.(\w+)\(/g), ([, name]) => name).filter((name) => !(name in storage));
    if (missing.length > 0) throw new Error(`${standIn} has no ${missing.join(", ")}, which upstream now uses`);
}

// The same for the window, and for the messages its popup sends. Its stand-in needs a page to run in, so it is read instead.
// `source`: window.js before it is minified, which gives `browser` another name.
async function checkWindowCalls(source) {
    const file = "page/window-browser.ts";
    const standIn = await readFile(path.join(root, file), "utf8");
    // An area is one line of the object, or ends with the next brace that stands as far left.
    const area = (name) => standIn.match(new RegExp(`^    ${name}: \\{(?:.*\\},$|[^]*?^    \\},$)`, "m"))?.[0] ?? "";
    // `i18n` is page/i18n.ts, which the other pages have too.
    checkCalls("window.js", file, source, (name, member) => name === "i18n" || new RegExp(`\\b${member}\\b`).test(area(name)));
    const sent = source.match(/\{[^{}]*\btarget: "background"[^{}]*/g)?.join("") ?? "";
    const messages = new Set(Array.from(sent.matchAll(/\baction: "(\w+)"/g), ([, action]) => action));
    if (messages.size === 0) throw new Error("found no messages in dist/window.js");
    const unknown = [...messages].filter((action) => !standIn.includes(`case "${action}"`));
    if (unknown.length > 0) throw new Error(`${file} does not know the message ${unknown.join(", ")}, which upstream now sends`);
}

// Upstream's values the Rust side needs, read from upstream's own modules so they follow it.
async function writeUpstreamValues(frameInputs) {
    const built = await esbuild.build({
        // The content scripts' stand-ins need a page, which Node is not.
        ...options(BACKGROUND_STAND_INS),
        stdin: {
            contents: `
                export { browser as backgroundBrowser } from "./page/background-browser.ts";
                export { browser as contentBrowser } from "./page/browser.ts";
                export { storage as backgroundStorage } from "./page/background-storage.ts";
                export { storage as contentStorage } from "./page/storage.ts";
                export { contentScripts, addedScripts } from "./page/content-scripts.ts";
                export { withWindowTexts } from "./page/window-texts.ts";
                export { default as catalog } from "@/public/_locales/en/messages.json";
                export { HEALTH_PROBLEMS, HEALTH_DETAIL_KEYS, healthKey } from "@/entrypoints/utils/health.ts";
                export { Platforms } from "@/entrypoints/enums/platforms.ts";
                export { ClaimFrequency } from "@/entrypoints/enums/claimFrequency.ts";
                export { ACCESS_GROUP_ORIGINS } from "@/entrypoints/utils/optionalAccess.ts";
                export { togglesEnabledWith } from "@/entrypoints/utils/platformToggles.ts";
                export { LOGIN_STATE_KEYS } from "@/entrypoints/utils/loginState.ts";
                export { storeLoginUrl } from "@/entrypoints/utils/loginUrls.ts";
                export { FAB_FREE_PAGE_URL } from "@/entrypoints/utils/fabGiveaway.ts";
                export { EPIC_API_URL } from "@/entrypoints/utils/epicGames.ts";
                export { STEAM_GAMES_URL } from "@/entrypoints/utils/steamGames.ts";`,
            resolveDir: root,
            loader: "ts",
        },
        format: "esm",
        write: false,
    });
    // page/browser.ts reaches for the page as it loads.
    globalThis.window = globalThis;
    const module = await import(`data:text/javascript;base64,${Buffer.from(built.outputFiles[0].text).toString("base64")}`);
    await checkBrowserCalls("background.js", "page/background-browser.ts", module.backgroundBrowser);
    await checkBrowserCalls("content.js", "page/browser.ts", module.contentBrowser);
    // Throws here, not in the window, when upstream dropped a text Lootnap replaces.
    try {
        module.withWindowTexts(module.catalog, "", true, false);
    } catch (error) {
        // Its own stack prints the whole module, which is a data: address.
        throw new Error(error.message);
    }
    await checkStorageCalls("background.js", "page/background-storage.ts", module.backgroundStorage);
    await checkStorageCalls("content.js", "page/storage.ts", module.contentStorage);
    const { Platforms, contentScripts, addedScripts, togglesEnabledWith, ACCESS_GROUP_ORIGINS } = module;
    const entrypoints = path.join(upstream, "entrypoints");
    checkScripts("page/content-scripts.ts", Object.keys(contentScripts), scriptIds(await readdir(entrypoints)));
    // Those the background adds to a page by their file's name.
    const added = Array.from((await readFile(path.join(dist, "background.js"), "utf8")).matchAll(/"\/(\w+)\.js"/g), ([, id]) => id);
    checkScripts("page/content-scripts.ts, addedScripts,", Object.keys(addedScripts), added);
    checkScripts(
        "page/frame.ts",
        scriptIds(frameInputs.map((file) => path.relative(entrypoints, path.resolve(file)).split(path.sep)[0])),
        Object.keys(contentScripts).filter((id) => contentScripts[id].allFrames),
    );
    const granted = new Set(Object.keys(ACCESS_GROUP_ORIGINS));
    // The switch each store has in upstream's popup, with those it turns on along with it.
    const store = (id, platform, toggle) => ({
        id,
        platform,
        login_url: module.storeLoginUrl(platform, null),
        // Where "Open store" leads, if not to the sign-in page, which sends a signed-in user on to the store.
        page_url: platform === Platforms.Fab ? module.FAB_FREE_PAGE_URL : null,
        login_key: module.LOGIN_STATE_KEYS[platform],
        toggles: [toggle, ...togglesEnabledWith(toggle, {}, granted)],
        // The same once GOG is on too: Prime Gaming then also claims its GOG codes.
        toggles_with_gog: [toggle, ...togglesEnabledWith(toggle, { gogCheck: true }, granted)],
        check_health_key: module.healthKey(platform, "check"),
        claim_health_key: module.healthKey(platform, "claim"),
    });
    const platformOf = {
        epic: Platforms.Epic,
        steam: Platforms.Steam,
        gog: Platforms.GOG,
        indiegala: Platforms.IndieGala,
        indiegalaWheel: Platforms.IndieGala,
        primegaming: Platforms.PrimeGaming,
        microsoft: Platforms.PrimeGaming,
        legacygames: Platforms.PrimeGaming,
    };
    const values = {
        version,
        claim_frequency: module.ClaimFrequency.EVERY_6_HOURS,
        health_problems: module.HEALTH_PROBLEMS,
        health_detail_keys: module.HEALTH_DETAIL_KEYS,
        stores: [
            store("epic", Platforms.Epic, "epicCheck"),
            store("fab", Platforms.Fab, "fabCheck"),
            store("steam", Platforms.Steam, "steamCheck"),
            store("gog", Platforms.GOG, "gogCheck"),
            store("indiegala", Platforms.IndieGala, "indieGalaCheck"),
            store("prime", Platforms.PrimeGaming, "primeGamingCheck"),
        ],
        scripts: [
            ...Object.entries(contentScripts).map(([id, { matches, allFrames = false, runAt = "document_idle", registration }]) => {
                if (runAt !== "document_idle") throw new Error(`page/run-scripts.ts cannot run ${id} at ${runAt}`);
                return { id, platform: platformOf[id], matches, allFrames, isRuntime: registration === "runtime" };
            }),
            // Never registered, so it runs only where the background adds it.
            { id: "fabCheckoutTab", platform: Platforms.Fab, matches: ACCESS_GROUP_ORIGINS.fab, allFrames: false, isRuntime: true },
        ],
        // The hosts the extension has access to: its two install-time ones and every optional group's.
        hosts: [...new Set([module.EPIC_API_URL, module.STEAM_GAMES_URL, ...Object.values(ACCESS_GROUP_ORIGINS).flat()]
            .map((origin) => new URL(origin.replace(/\*/g, "")).host))],
    };
    // JSON drops undefined values, so a renamed export would go unseen.
    const check = (value, at) => {
        if (value === undefined) throw new Error(`upstream no longer exports what ${at} is read from`);
        if (typeof value === "object" && value !== null) Object.entries(value).forEach(([key, inner]) => check(inner, `${at}.${key}`));
    };
    check(values, "upstream.json");
    const file = path.join(dist, "upstream.json");
    await writeFile(file, `${JSON.stringify(values, null, 2)}\n`);
    // So a source that was saved since then is newer than the bundle, which may have the text from before.
    await utimes(file, startedAt, startedAt);
}

await rm(dist, { recursive: true, force: true });
await mkdir(dist, { recursive: true });
const background = options(BACKGROUND_STAND_INS);
await bundle("background.ts", "background.js", BACKGROUND_STAND_INS, "production", { plugins: [...background.plugins, whatsNew] });
await bundle("content.ts", "content.js", CONTENT_STAND_INS);
await bundle("content.ts", "content-capture.js", CONTENT_STAND_INS, "capture");
const frame = await bundle("frame.ts", "frame.js", CONTENT_STAND_INS);
const popup = options(WINDOW_STAND_INS);
const windowOptions = {
    plugins: [...popup.plugins, windowHeader, noAsking, startAtLogin, loginStatus, serverSettings, serverTime, retryAnytime, whatsNew, problemReport],
    alias: { ...popup.alias, "react-dom/client": "preact/compat/client" },
    jsx: "automatic",
    jsxImportSource: "preact",
    minify: true,
};
await bundle("window.ts", "window.js", WINDOW_STAND_INS, "production", windowOptions);
const readable = await bundle("window.ts", "window.js", WINDOW_STAND_INS, "production", { ...windowOptions, minify: false, write: false });
await checkWindowCalls(readable.outputFiles.find(({ path: file }) => file.endsWith(".js")).text);
await bundle("web.ts", "web.js", WINDOW_STAND_INS, "production", { ...windowOptions, plugins: [webMenu, ...windowOptions.plugins] });
// Neither has any of upstream's popup in it, so there is nothing to change.
for (const name of ["computer.ts", "store.tsx"]) {
    await bundle(name, `${path.parse(name).name}.js`, WINDOW_STAND_INS, "production", { ...windowOptions, plugins: popup.plugins, inject: [] });
}
const icon = path.join(root, "icons", "icon.svg");
await writeFile(
    path.join(dist, "logo.svg"),
    replaceOnce(await readFile(icon, "utf8"), 'viewBox="0 0 1024 1024"', 'viewBox="100 100 824 824"', icon),
);
await bundle("schedule.ts", "schedule.js", BACKGROUND_STAND_INS, "production", { format: "esm", minify: true });
// Last: build.rs takes the age of upstream.json for that of all of dist/.
await writeUpstreamValues(Object.keys(frame.metafile.inputs));
console.log("wrote dist/");
