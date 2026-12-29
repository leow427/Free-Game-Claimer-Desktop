// Has an installed Lootnap update itself, as its users' will: builds two versions, installs the older one, serves the newer one on
// this machine and waits for the tray to do the rest. Before that, two updates that must be refused. The versions are signed
// with a key made here, and know this server only. For a machine of GitHub's (.github/workflows/updates.yml): it installs
// Lootnap over the one that is there.
//
// With --from-fgcd the older one is 0.1.1 from its tag, which was still called Free Game Claimer Desktop: the update gives all of
// it the new name, and the user keeps their settings and sign-ins (src/old_name.rs).
//
// With --container the older one is in the image for servers, built from container/Dockerfile (docs/container.md).
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, openSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import path from "node:path";

if (!process.env.GITHUB_ACTIONS) {
    throw new Error("This replaces the Lootnap installed on this computer. It is for GitHub's machines only.");
}

const NEW = "99.0.0";
const NEWEST = "99.1.0";
const PORT = 8427;
const UPDATED = 4; // src/update.rs
const NOT_INSTALLED = 5;
const BUSY = 3; // src/main.rs
const made = path.join(tmpdir(), "lootnap-update");
const isContainer = process.argv[2] === "--container";
/// This machine, as the Lootnap that is tried reaches it.
const HOST = isContainer ? run("docker", ["network", "inspect", "bridge", "--format", "{{(index .IPAM.Config 0).Gateway}}"]) : "127.0.0.1";
const serverUrl = `http://${HOST}:${PORT}`;

/** The app as it is called now, or was. `NAME`: `productName` in tauri.conf.json, and `PROGRAM` its `mainBinaryName`. */
const app = ({ NAME, ID, PROGRAM }) => ({
    darwin: {
        bundle: "app",
        target: "darwin-aarch64",
        file: () => `macos/${NAME}.app.tar.gz`,
        program: `/Applications/${NAME}.app/Contents/MacOS/${PROGRAM}`,
        startsAtLogin: path.join(homedir(), `Library/LaunchAgents/${ID}.plist`),
        data: path.join(homedir(), "Library/Application Support", ID),
        install: (file) => run("tar", ["-xzf", file, "-C", "/Applications"]),
        running: () => lines("pgrep", ["-x", PROGRAM]),
        installedVersion() {
            return run(this.program, ["version"]);
        },
    },
    win32: {
        bundle: "nsis",
        target: "windows-x86_64",
        file: (version) => `nsis/${NAME}_${version}_x64-setup.exe`,
        program: path.join(process.env.LOCALAPPDATA ?? "", NAME, `${PROGRAM}.exe`),
        shortcut: path.join(process.env.APPDATA ?? "", `Microsoft/Windows/Start Menu/Programs/${NAME}.lnk`),
        data: path.join(process.env.APPDATA ?? "", ID),
        install: (file) => run(file, ["/S"]),
        running: () => lines("powershell", ["-NoProfile", "-Command", `(Get-Process ${PROGRAM} -ErrorAction SilentlyContinue).Id`]),
        installedVersion() {
            const key = `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${NAME}`;
            const listed = run("reg", ["query", key, "/v", "DisplayVersion"]).split(/\s+/).at(-1);
            const own = run(this.program, ["version"]);
            check(listed === own, `Windows lists ${listed}, the program is ${own}`);
            return own;
        },
    },
    linux: {
        bundle: "deb",
        target: process.arch === "arm64" ? "linux-aarch64" : "linux-x86_64",
        file: (version) => `deb/${NAME}_${version}_${process.arch === "arm64" ? "arm64" : "amd64"}.deb`,
        program: `/usr/bin/${PROGRAM}`,
        startsAtLogin: path.join(homedir(), `.config/autostart/${ID}.desktop`),
        data: path.join(homedir(), ".local/share", ID),
        install: (file) => run("sudo", ["apt-get", "install", "-y", file]),
        running: () => lines("pgrep", ["-x", PROGRAM]),
        // The package's own stays, and hands over to the newest one here.
        installedVersion() {
            const versions = path.join(this.data, "versions");
            const found = existsSync(versions) ? readdirSync(versions).filter((name) => /^\d/.test(name)) : [];
            check(found.length < 2, `more than one version was kept: ${found}`);
            return found[0] ?? run(this.program, ["version"]);
        },
    },
})[process.platform];
const system = app({ NAME: "Lootnap", ID: "io.github.leow427.lootnap", PROGRAM: "lootnap" });
const fgcd = app({ NAME: "Free Game Claimer Desktop", ID: "io.github.leow427.fgcd", PROGRAM: "fgcd" });
/// The container's one folder.
const config = path.join(made, "config");
if (isContainer) {
    system.data = path.join(config, "xdg/data", path.basename(system.data));
}
const log = path.join(system.data, "attempts.jsonl");

function run(command, args, options = {}) {
    return execFileSync(command, args, { encoding: "utf8", ...options }).trim();
}

function lines(command, args) {
    return (spawnSync(command, args, { encoding: "utf8" }).stdout ?? "").split(/\s+/).filter(Boolean);
}

function check(isTrue, what) {
    if (!isTrue) {
        throw new Error(what);
    }
}

function same(actual, expected, what) {
    check(actual === expected, `${what}: expected ${expected}, got ${actual}`);
    console.log(`ok: ${what}: ${actual}`);
}

async function until(what, isDone, seconds = 60) {
    for (let waited = 0; waited < seconds * 4; waited++) {
        if (isDone()) {
            return console.log(`ok: ${what}`);
        }
        await new Promise((resolve) => setTimeout(resolve, 250));
    }
    throw new Error(`Not within ${seconds} s: ${what}`);
}

/// The log's lines of one kind.
function events(name) {
    const text = existsSync(log) ? readFileSync(log, "utf8") : "";
    return text.split("\n").filter(Boolean).map((line) => JSON.parse(line)).filter(({ event }) => event === name);
}

const tauri = (args, env = {}, cwd = ".") =>
    execFileSync(process.execPath, ["node_modules/@tauri-apps/cli/tauri.js", ...args], { cwd, stdio: "inherit", env: { ...process.env, ...env } });

const key = path.join(made, "key");
const signingKey = { TAURI_SIGNING_PRIVATE_KEY_PATH: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" };

/// Has a build take updates from here.
const plugins = () => ({
    updater: {
        pubkey: readFileSync(`${key}.pub`, "utf8"),
        endpoints: [`${serverUrl}/latest.json`],
        dangerousInsecureTransportProtocol: true,
    },
});

const ownVersion = () => /^version = "(.*)"$/m.exec(readFileSync("Cargo.toml", "utf8"))[1];

/// The file that installs `version`, as release-files.sh makes it, of the app whose code is in `folder`.
function build(version, of = system, folder = ".") {
    const cargo = path.join(folder, "Cargo.toml");
    writeFileSync(cargo, readFileSync(cargo, "utf8").replace(/^version = ".*"$/m, `version = "${version}"`));
    const config = { bundle: { createUpdaterArtifacts: process.platform === "darwin" }, plugins: plugins() };
    const env = { TAURI_SIGNING_PRIVATE_KEY: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "", CARGO_TARGET_DIR: path.resolve("target") };
    tauri(["build", "--ci", "--bundles", system.bundle, "--config", JSON.stringify(config)], env, folder);
    const file = path.join(made, `${version}${path.extname(of.file(version))}`);
    copyFileSync(path.join("target/release/bundle", of.file(version)), file);
    return file;
}

function signature(file, version) {
    tauri(["signer", "sign", "--app-version", version, file], signingKey);
    return readFileSync(`${file}.sig`, "utf8");
}

let offered;
/// The cookies of whoever asked for /cookie last.
let brought;
const server = createServer((request, response) => {
    const { pathname } = new URL(request.url, serverUrl);
    console.log(`served: ${pathname}`);
    if (pathname === "/cookie") {
        brought = request.headers.cookie ?? "";
        response.writeHead(200, { "Set-Cookie": "signed=in; Max-Age=864000", "Content-Type": "text/html" }).end("<p>a store</p>");
    } else if (!offered) {
        response.writeHead(404).end();
    } else if (pathname === "/latest.json") {
        const update = { signature: offered.signature, url: offered.url ?? `${serverUrl}/update` };
        response.end(JSON.stringify({ version: offered.version, platforms: { [system.target]: update } }));
    } else {
        response.end(offered.file);
    }
});

/// The exit code. Not spawnSync, which would keep the server from answering.
const ends = (program, ...args) => new Promise((resolve) => spawn(program, args, { stdio: "inherit" }).on("exit", resolve));

/// `lootnap update` by hand.
const update = (program = system.program) => ends(program, "update");

function startTray(program = system.program) {
    const output = openSync(path.join(made, "tray.log"), "a");
    spawn(program, ["--login"], { detached: true, stdio: ["ignore", output, output] }).unref();
}

async function stopTray() {
    system.running().forEach((id) => process.kill(Number(id)));
    await until("Lootnap ended", () => system.running().length === 0);
}

async function refuse(what, offer, reason, old) {
    offered = offer;
    same(await update(), NOT_INSTALLED, `${what} is refused`);
    same(events("update_failed").at(-1).reason, reason, "the reason");
    same(system.installedVersion(), old, "the old version is left");
}

/// A signed update to `version` that is no package. From GitHub, as real updates are: the rest here does without HTTPS and its
/// certificates.
async function junk(version) {
    const url = `https://raw.githubusercontent.com/${process.env.GITHUB_REPOSITORY}/${process.env.GITHUB_SHA}/LICENSE`;
    const license = await fetch(url);
    check(license.ok, `${url}: ${license.status}`);
    const file = path.join(made, "junk");
    writeFileSync(file, Buffer.from(await license.arrayBuffer()));
    return { version, signature: signature(file, version), url };
}

/// Claiming is switched off, so that no store is visited.
function switchClaimingOff() {
    mkdirSync(system.data, { recursive: true });
    writeFileSync(path.join(system.data, "storage.json"), JSON.stringify({ "local:active": false }));
}

rmSync(made, { recursive: true, force: true });
mkdirSync(made, { recursive: true });
tauri(["signer", "generate", "--ci", "--password", "", "--write-keys", key]);

/// Refused updates, a good one, and what one leaves that is cut off.
async function tryUpdates() {
    const old = ownVersion();
    const oldFile = build(old);
    const newFile = build(NEW);
    const good = { version: NEW, signature: signature(newFile, NEW), file: readFileSync(newFile) };

    system.install(oldFile);
    same(system.installedVersion(), old, "installed");
    switchClaimingOff();

    const changed = Buffer.from(good.file);
    changed[changed.length >> 1] ^= 1;
    await refuse("an update with one bit changed", { ...good, file: changed }, "the new version is not signed as it should be", old);
    await refuse("an old version announced as a new one", { ...good, version: "100.0.0" }, "the new version is not signed as it should be", old);
    await refuse("a signed file that does not install", await junk(NEW), "the new version could not be put in place", old);
    same(events("update_failed").length, 3, "refusals in the log");

    offered = good;
    startTray();
    await until("the tray updated Lootnap", () => events("updated").some(({ version }) => version === NEW), 120);
    await until("the new version runs", () => events("app_started").at(-1)?.version === NEW);
    same(system.installedVersion(), NEW, "installed");
    // The old one may still be ending.
    await until("one Lootnap is running", () => system.running().length === 1);
    if (process.platform === "win32") {
        await until("the old program is gone", () => !existsSync(system.program.replace("lootnap.exe", "lootnap-old.exe")));
    }

    await stopTray();
    startTray();
    await until("the new version runs after a restart too", () => events("app_started").length === 3);
    same(events("app_started").at(-1).version, NEW, "started");
    same(await update(), 0, "there is no newer one");
    await stopTray();

    if (process.platform === "win32") {
        // As an update leaves it that is cut off while the installer writes.
        const oldProgram = system.program.replace("lootnap.exe", "lootnap-old.exe");
        copyFileSync(system.program, oldProgram);
        writeFileSync(system.program, "damaged");
        startTray(oldProgram);
        await until("the old program put the damaged one right", () => events("app_started").length === 4);
        await until("the old program is gone again", () => !existsSync(oldProgram));
        same(system.installedVersion(), NEW, "put right");
        await stopTray();
    }
    if (process.platform === "linux") {
        writeFileSync(path.join(system.data, "versions", NEW, "usr/bin/lootnap"), "damaged");
        startTray();
        await until("a start with a damaged new version", () => events("app_started").length === 4);
        same(events("app_started").at(-1).version, old, "the package's own version started");
        await stopTray();
    }
}

/// Has a web engine open /cookie with what the app of that `data`'s identifier has stored, and keep what it gets. Gives the
/// cookies it brought.
async function visit(of) {
    brought = undefined;
    const url = `${serverUrl}/cookie`;
    if (process.platform === "darwin") {
        const contents = path.join(made, `${path.basename(of.data)}.app/Contents`);
        mkdirSync(path.join(contents, "MacOS"), { recursive: true });
        const keys = { CFBundleIdentifier: path.basename(of.data), CFBundleExecutable: "visit", CFBundlePackageType: "APPL" };
        const plist = Object.entries(keys).map(([name, value]) => `<key>${name}</key><string>${value}</string>`).join("");
        writeFileSync(path.join(contents, "Info.plist"), `<?xml version="1.0"?><plist version="1.0"><dict>${plist}
            <key>LSUIElement</key><true/><key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoads</key><true/></dict></dict></plist>`);
        const program = path.join(contents, "MacOS/visit");
        run("clang", ["-fobjc-arc", "-framework", "AppKit", "-framework", "WebKit", "-o", program, "scripts/visit.m"]);
        same(await ends(program, url), 0, "the visit's exit code");
    } else if (process.platform === "win32") {
        // WebView2 is Edge.
        const { chromium } = await import("playwright-core");
        const profile = path.join(process.env.LOCALAPPDATA, path.basename(of.data), "EBWebView");
        const browser = await chromium.launchPersistentContext(profile, { channel: "msedge", headless: true });
        await (await browser.newPage()).goto(url);
        await browser.close();
    } else {
        // WebKitGTK reads it from this file, whatever the program is called.
        const file = path.join(of.data, "cookies");
        brought = existsSync(file) ? readFileSync(file, "utf8") : "";
        writeFileSync(file, "signed=in");
    }
    return brought;
}

/// 0.1.1's code. It builds in this build's folder, which has the same dependencies.
function checkOut(tag) {
    const folder = path.join(made, tag);
    const inherit = { stdio: "inherit" };
    execFileSync("git", ["fetch", "--depth", "1", "origin", "tag", tag], inherit);
    execFileSync("git", ["worktree", "add", folder, tag], inherit);
    execFileSync("git", ["-C", folder, "submodule", "update", "--init"], inherit);
    execFileSync("npm", ["ci"], { ...inherit, cwd: folder, shell: true });
    return folder;
}

/// Lootnap is started while FGCD has the data, as by FGCD itself once its update is in place and its window still open. WebKit
/// would then make a store under the new name, and the sign-ins could never move there.
async function tryTooEarly(file) {
    system.install(file);
    const lock = 'open(my $lock, ">", $ARGV[0]) or die; flock($lock, LOCK_EX) or die; $| = 1; print "held"; sleep';
    const claim = spawn("perl", ["-MFcntl=:flock", "-e", lock, path.join(fgcd.data, "webview.lock")]);
    await new Promise((resolve) => claim.stdout.once("data", resolve));
    // Nobody is there to press OK.
    const user = setInterval(() => spawnSync("pkill", ["-x", "osascript"]), 1000);
    same(await ends(system.program, "window"), BUSY, "Lootnap leaves everything while FGCD claims");
    clearInterval(user);
    same(await ends(system.program, "update", "--from", "0.1.1"), UPDATED, "FGCD hears that its update is in place");
    claim.kill();
    same(existsSync(path.join(homedir(), "Library/WebKit", path.basename(system.data))), false, "a store under the new name");
    rmSync("/Applications/Lootnap.app", { recursive: true });
}

/// Free Game Claimer Desktop becomes Lootnap.
async function tryNewName() {
    const old = "0.1.1";
    const oldFile = build(old, fgcd, checkOut(`v${old}`));
    const [newer, newest] = [NEW, NEWEST].map((version) => {
        const file = build(version);
        return { version, signature: signature(file, version), file: readFileSync(file), path: file };
    });

    fgcd.install(oldFile);
    same(fgcd.installedVersion(), old, "installed");
    mkdirSync(fgcd.data, { recursive: true });
    const settings = { "local:active": false, "local:epicLoggedIn": true, "fgcd:format": 1, "fgcd:sessionsOf": path.basename(fgcd.data) };
    writeFileSync(path.join(fgcd.data, "storage.json"), JSON.stringify(settings));
    same(await visit(fgcd), "", "cookies before the first visit");
    same(await visit(fgcd), "signed=in", "the cookie before the update");

    if (process.platform === "darwin") {
        await tryTooEarly(newer.path);
    }
    offered = newer;
    startTray(fgcd.program);
    await until("FGCD has updated itself, and Lootnap runs", () => events("app_started").at(-1)?.version === NEW, 180);
    same(events("updated").at(-1).version, NEW, "the log came along");
    await until("only Lootnap is running", () => system.running().length === 1 && fgcd.running().length === 0);
    const stored = () => JSON.parse(readFileSync(path.join(system.data, "storage.json"), "utf8"));
    same(stored()["lootnap:sessionsOf"], path.basename(system.data), "whose sign-ins are recorded");
    same(stored()["local:epicLoggedIn"], true, "a sign-in that was recorded");
    same(existsSync(path.join(fgcd.data, "storage.json")), false, "FGCD's settings are left");
    // Nobody is there to be told, or somebody was.
    console.log(`the news is ${existsSync(path.join(system.data, "renamed.news")) ? "still to be told" : "told"}`);
    same(await visit(system), "signed=in", "the cookie after the update");

    // Only the user can exchange the package on Linux, so its own program stays the way in until then.
    let start = system.program;
    if (process.platform === "linux") {
        start = fgcd.program;
        same(readdirSync(fgcd.data).join(), "versions", "left for FGCD's package");
    } else {
        same(existsSync(fgcd.data), false, "FGCD's folder is left");
    }
    if (process.platform === "darwin") {
        same(existsSync(path.join(fgcd.program, "../../..")), false, "the app under its old name is left");
    }
    if (process.platform === "win32") {
        // The folder keeps its name: Windows and the user's shortcuts know it.
        start = path.join(path.dirname(fgcd.program), "lootnap.exe");
        same(existsSync(system.shortcut) && !existsSync(fgcd.shortcut), true, "the Start menu has Lootnap only");
        const listed = lines("reg", ["query", "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"]).join(" ");
        same(listed.includes("Uninstall\\Lootnap") && !listed.includes("Free Game"), true, "Windows lists Lootnap only");
        const atLogin = run("reg", ["query", "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run"]);
        same(atLogin.includes(`${start}" --login`) && atLogin.includes("lootnap") && !atLogin.includes("leow427.fgcd"), true, "Start at login starts Lootnap");
        const beside = readdirSync(path.dirname(start)).filter((name) => /^(fgcd|lootnap)-/.test(name));
        await until("the old program is gone", () => beside.every((name) => !existsSync(path.join(path.dirname(start), name))));
    } else {
        same(existsSync(fgcd.startsAtLogin), false, "FGCD's Start at login is left");
        same(readFileSync(system.startsAtLogin, "utf8").includes(start), true, "Start at login starts Lootnap");
    }
    await stopTray();

    if (process.platform === "darwin") {
        // As a first start by hand writes it, which leaves the app its old name.
        writeFileSync(system.startsAtLogin, readFileSync(system.startsAtLogin, "utf8").replace(start, start.replace("Lootnap.app", "Free Game Claimer Desktop.app")));
    }

    // As every later update.
    offered = newest;
    same(await update(start), UPDATED, "Lootnap updates itself");
    startTray(start);
    await until("the newest version runs", () => events("app_started").at(-1)?.version === NEWEST);
    if (process.platform === "darwin") {
        same(readFileSync(system.startsAtLogin, "utf8").includes(start), true, "Start at login knows the app's new name");
    }
    await stopTray();
    // What a shortcut of the user's own may still start.
    if (process.platform !== "linux") {
        const count = events("app_started").length;
        startTray(path.join(path.dirname(start), path.basename(fgcd.program)));
        await until("the old name starts Lootnap too", () => events("app_started").length === count + 1);
        await stopTray();
    }
    if (process.platform === "linux") {
        system.install(newest.path);
        same(existsSync("/usr/share/applications/Free Game Claimer Desktop.desktop"), false, "FGCD's package is left");
        startTray();
        await until("FGCD's folder is gone", () => !existsSync(fgcd.data));
        await until("Start at login starts the new package", () => readFileSync(system.startsAtLogin, "utf8").includes('"/usr/bin/lootnap"'));
        await stopTray();
    }
    same(stored()["local:epicLoggedIn"], true, "the sign-in is still recorded");
}

/// The image stays as it is, and its Lootnap goes on as the newer one in the data folder.
async function tryContainer() {
    const [image, name] = ["lootnap-old", "lootnap-update"];
    const old = ownVersion();
    // Before `build`, which changes the version.
    const setting = `TAURI_CONFIG=${JSON.stringify({ plugins: plugins() })}`;
    execFileSync("docker", ["build", "-f", "container/Dockerfile", "--build-arg", setting, "-t", image, "."], { stdio: "inherit" });
    const newFile = build(NEW);
    const good = { version: NEW, signature: signature(newFile, NEW), file: readFileSync(newFile) };
    switchClaimingOff();

    const [user, group] = [process.getuid(), process.getgid()];
    const settings = [`USER_ID=${user}`, `GROUP_ID=${group}`, "WEB_AUTHENTICATION_PASSWORD=nobody-looks-here"];
    const start = (...more) =>
        run("docker", ["run", "-d", "--name", name, "-v", `${config}:/config`, ...[...settings, ...more].flatMap((one) => ["-e", one]), image]);
    const remove = () => {
        const { stdout, stderr } = spawnSync("docker", ["logs", name], { encoding: "utf8" });
        writeFileSync(path.join(made, "tray.log"), `${stdout}${stderr}`, { flag: "a" });
        spawnSync("docker", ["rm", "-f", name]);
    };
    // `lootnap update` by hand.
    const updateInside = () =>
        ends("docker", "exec", "-u", `${user}:${group}`, "-e", "DISPLAY=:0", "-e", "XDG_DATA_HOME=/config/xdg/data", name, "lootnap", "update");
    const processes = () => (spawnSync("docker", ["exec", name, "pgrep", "-xa", "lootnap"], { encoding: "utf8" }).stdout ?? "").split("\n").filter(Boolean);
    const isPageOf = (line) => line.endsWith(" window");
    /// The tray and its page, both of the new version, and nothing twice.
    const isNewOne = () => {
        const all = processes();
        return all.length === 2 && all.filter(isPageOf).length === 1 && all.every((line) => line.includes(`/versions/${NEW}/`));
    };
    const started = () => events("app_started").map(({ version }) => version).join();

    try {
        offered = good;
        start();
        await until("the container's Lootnap updated itself", () => events("updated").some(({ version }) => version === NEW), 180);
        await until("the new version and its page run", isNewOne);
        // A second one beside it would be started over and over.
        await new Promise((resolve) => setTimeout(resolve, 15_000));
        same(started(), [old, NEW].join(), "started");
        same(isNewOne(), true, "still one Lootnap and its page");
        same(run("docker", ["inspect", "-f", "{{.State.Running}} {{.RestartCount}}", name]), "true 0", "the container went on");

        offered = await junk(NEWEST);
        same(await updateInside(), NOT_INSTALLED, "a signed file that does not install is refused");
        same(events("update_failed").at(-1).reason, "the new version could not be put in place", "the reason");

        // As `docker compose up -d` does after a change to compose.yaml.
        remove();
        start();
        await until("a new container of the old image goes on as the new version", () => started() === [old, NEW, NEW].join());

        // As if the new version needed an image that is newer than this one.
        remove();
        start("LOOTNAP_CONTAINER=0");
        await until("an image that is too old keeps its own Lootnap", () => started() === [old, NEW, NEW, old].join());
        offered = good;
        same(await updateInside(), NOT_INSTALLED, "an image that is too old takes no update");
    } finally {
        remove();
    }
}

server.listen(PORT, HOST);
try {
    await (isContainer ? tryContainer() : process.argv[2] === "--from-fgcd" ? tryNewName() : tryUpdates());
} finally {
    server.close();
    for (const file of [log, path.join(made, "tray.log")]) {
        console.log(`--- ${file}\n${existsSync(file) ? readFileSync(file, "utf8") : "missing"}`);
    }
}
