// Has an installed FGCD update itself, as its users' will: builds two versions, installs the older one, serves the newer one on
// this machine and waits for the tray to do the rest. Before that, two updates that must be refused. The versions are signed
// with a key made here, and know this server only. For a machine of GitHub's (.github/workflows/updates.yml): it installs
// FGCD over the one that is there.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, openSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import path from "node:path";

if (!process.env.GITHUB_ACTIONS) {
    throw new Error("This replaces the FGCD installed on this computer. It is for GitHub's machines only.");
}

const NAME = "Free Game Claimer Desktop";
const ID = "io.github.leow427.fgcd";
const NEW = "99.0.0";
const PORT = 8427;
const NOT_INSTALLED = 5; // src/update.rs
const made = path.join(tmpdir(), "fgcd-update");
const serverUrl = `http://127.0.0.1:${PORT}`;

const SYSTEMS = {
    darwin: {
        bundle: "app",
        target: "darwin-aarch64",
        file: () => `macos/${NAME}.app.tar.gz`,
        program: `/Applications/${NAME}.app/Contents/MacOS/fgcd`,
        data: path.join(homedir(), "Library/Application Support", ID),
        install: (file) => run("tar", ["-xzf", file, "-C", "/Applications"]),
        running: () => lines("pgrep", ["-x", "fgcd"]),
        installedVersion() {
            return run(this.program, ["version"]);
        },
    },
    win32: {
        bundle: "nsis",
        target: "windows-x86_64",
        file: (version) => `nsis/${NAME}_${version}_x64-setup.exe`,
        program: path.join(process.env.LOCALAPPDATA ?? "", NAME, "fgcd.exe"),
        data: path.join(process.env.APPDATA ?? "", ID),
        install: (file) => run(file, ["/S"]),
        running: () => lines("powershell", ["-NoProfile", "-Command", "(Get-Process fgcd -ErrorAction SilentlyContinue).Id"]),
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
        target: "linux-x86_64",
        file: (version) => `deb/${NAME}_${version}_amd64.deb`,
        program: "/usr/bin/fgcd",
        data: path.join(homedir(), ".local/share", ID),
        install: (file) => run("sudo", ["apt-get", "install", "-y", file]),
        running: () => lines("pgrep", ["-x", "fgcd"]),
        // The package's own stays, and hands over to the newest one here.
        installedVersion() {
            const versions = path.join(this.data, "versions");
            const found = existsSync(versions) ? readdirSync(versions).filter((name) => /^\d/.test(name)) : [];
            check(found.length < 2, `more than one version was kept: ${found}`);
            return found[0] ?? run(this.program, ["version"]);
        },
    },
};
const system = SYSTEMS[process.platform];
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

const tauri = (args, env = {}) =>
    execFileSync(process.execPath, ["node_modules/@tauri-apps/cli/tauri.js", ...args], { stdio: "inherit", env: { ...process.env, ...env } });

const key = path.join(made, "key");
const signingKey = { TAURI_SIGNING_PRIVATE_KEY_PATH: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" };

/// The file that installs `version`, as release-files.sh makes it.
function build(version) {
    writeFileSync("Cargo.toml", readFileSync("Cargo.toml", "utf8").replace(/^version = ".*"$/m, `version = "${version}"`));
    const config = {
        bundle: { createUpdaterArtifacts: process.platform === "darwin" },
        plugins: {
            updater: {
                pubkey: readFileSync(`${key}.pub`, "utf8"),
                endpoints: [`${serverUrl}/latest.json`],
                dangerousInsecureTransportProtocol: true,
            },
        },
    };
    tauri(["build", "--ci", "--bundles", system.bundle, "--config", JSON.stringify(config)], {
        TAURI_SIGNING_PRIVATE_KEY: key,
        TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "",
    });
    const file = path.join(made, `${version}${path.extname(system.file(version))}`);
    copyFileSync(path.join("target/release/bundle", system.file(version)), file);
    return file;
}

function signature(file, version) {
    tauri(["signer", "sign", "--app-version", version, file], signingKey);
    return readFileSync(`${file}.sig`, "utf8");
}

let offered;
const server = createServer((request, response) => {
    const { pathname } = new URL(request.url, serverUrl);
    console.log(`served: ${pathname}`);
    if (!offered) {
        response.writeHead(404).end();
    } else if (pathname === "/latest.json") {
        const update = { signature: offered.signature, url: offered.url ?? `${serverUrl}/update` };
        response.end(JSON.stringify({ version: offered.version, platforms: { [system.target]: update } }));
    } else {
        response.end(offered.file);
    }
});

/// `fgcd update` by hand: its exit code. Not spawnSync, which would keep the server from answering.
function update() {
    return new Promise((resolve) => spawn(system.program, ["update"], { stdio: "inherit" }).on("exit", resolve));
}

function startTray(program = system.program) {
    const output = openSync(path.join(made, "tray.log"), "a");
    spawn(program, ["--login"], { detached: true, stdio: ["ignore", output, output] }).unref();
}

async function stopTray() {
    system.running().forEach((id) => process.kill(Number(id)));
    await until("FGCD ended", () => system.running().length === 0);
}

async function refuse(what, offer, reason) {
    offered = offer;
    same(await update(), NOT_INSTALLED, `${what} is refused`);
    same(events("update_failed").at(-1).reason, reason, "the reason");
    same(system.installedVersion(), old, "the old version is left");
}

rmSync(made, { recursive: true, force: true });
mkdirSync(made, { recursive: true });
tauri(["signer", "generate", "--ci", "--password", "", "--write-keys", key]);
const old = /^version = "(.*)"$/m.exec(readFileSync("Cargo.toml", "utf8"))[1];
const oldFile = build(old);
const newFile = build(NEW);
const good = { version: NEW, signature: signature(newFile, NEW), file: readFileSync(newFile) };

system.install(oldFile);
same(system.installedVersion(), old, "installed");
// Claiming is switched off, so that no store is visited.
mkdirSync(system.data, { recursive: true });
writeFileSync(path.join(system.data, "storage.json"), JSON.stringify({ "local:active": false }));
server.listen(PORT, "127.0.0.1");

try {
    const changed = Buffer.from(good.file);
    changed[changed.length >> 1] ^= 1;
    await refuse("an update with one bit changed", { ...good, file: changed }, "the new version is not signed as it should be");
    await refuse("an old version announced as a new one", { ...good, version: "100.0.0" }, "the new version is not signed as it should be");
    // From GitHub, as real updates are: the rest here does without HTTPS and its certificates.
    const url = `https://raw.githubusercontent.com/${process.env.GITHUB_REPOSITORY}/${process.env.GITHUB_SHA}/LICENSE`;
    const license = await fetch(url);
    check(license.ok, `${url}: ${license.status}`);
    const junk = path.join(made, "junk");
    writeFileSync(junk, Buffer.from(await license.arrayBuffer()));
    await refuse("a signed file that does not install", { version: NEW, signature: signature(junk, NEW), url }, "the new version could not be put in place");
    same(events("update_failed").length, 3, "refusals in the log");

    offered = good;
    startTray();
    await until("the tray updated FGCD", () => events("updated").some(({ version }) => version === NEW), 120);
    await until("the new version runs", () => events("app_started").at(-1)?.version === NEW);
    same(system.installedVersion(), NEW, "installed");
    // The old one may still be ending.
    await until("one FGCD is running", () => system.running().length === 1);
    if (process.platform === "win32") {
        await until("the old program is gone", () => !existsSync(system.program.replace("fgcd.exe", "fgcd-old.exe")));
    }

    await stopTray();
    startTray();
    await until("the new version runs after a restart too", () => events("app_started").length === 3);
    same(events("app_started").at(-1).version, NEW, "started");
    same(await update(), 0, "there is no newer one");
    await stopTray();

    if (process.platform === "win32") {
        // As an update leaves it that is cut off while the installer writes.
        const oldProgram = system.program.replace("fgcd.exe", "fgcd-old.exe");
        copyFileSync(system.program, oldProgram);
        writeFileSync(system.program, "damaged");
        startTray(oldProgram);
        await until("the old program put the damaged one right", () => events("app_started").length === 4);
        await until("the old program is gone again", () => !existsSync(oldProgram));
        same(system.installedVersion(), NEW, "put right");
        await stopTray();
    }
    if (process.platform === "linux") {
        writeFileSync(path.join(system.data, "versions", NEW, "usr/bin/fgcd"), "damaged");
        startTray();
        await until("a start with a damaged new version", () => events("app_started").length === 4);
        same(events("app_started").at(-1).version, old, "the package's own version started");
        await stopTray();
    }
} finally {
    server.close();
    for (const file of [log, path.join(made, "tray.log")]) {
        console.log(`--- ${file}\n${existsSync(file) ? readFileSync(file, "utf8") : "missing"}`);
    }
}
