// The way in on Windows: the environment variables of WebView2 itself. The test user's part is outside the app there:
// user-windows.ps1 sees and uses the windows and the menu, and WebView2's debugging port the pages.

import { execFile, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { connect } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { promisify } from "node:util";

const PREFIX = "lootnap-fake-store-";
const LOOK_MS = 200;
/** Where Windows keeps the notifications it shows. */
const NOTIFICATIONS = join(homedir(), "AppData", "Local", "Microsoft", "Windows", "Notifications", "wpndatabase.db");

/** By name: { dir, userPort } of each test copy. */
const copies = new Map();
/** By process id: its connection to the test user. */
const met = new Map();
const questions = new Map();
let count = 0;
let hands;

function ask(question) {
    const id = ++count;
    return new Promise((resolve, reject) => {
        questions.set(id, { resolve, reject });
        hands.stdin.write(`${JSON.stringify({ id, ...question })}\n`);
    });
}

function hear(line) {
    if (!line.startsWith("{")) return;
    const { id, value, error } = JSON.parse(line);
    const { resolve, reject } = questions.get(id);
    questions.delete(id);
    if (error) reject(new Error(error));
    else resolve(value);
}

const GONE = "the page is gone";

/** What `expression` gives in the page at that address of the debugging port. */
function evaluate(address, expression) {
    return new Promise((resolve, reject) => {
        const socket = new WebSocket(address);
        const params = { expression, returnByValue: true, awaitPromise: true };
        socket.onopen = () => socket.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params }));
        socket.onerror = () => reject(new Error(GONE));
        socket.onclose = () => reject(new Error(GONE));
        socket.onmessage = ({ data }) => {
            const { id, result, error } = JSON.parse(data);
            // An event, such as that the page closes.
            if (!id) return;
            const said = result?.exceptionDetails;
            // The page went on to another address before it answered.
            if (/navigated or closed|context was destroyed/.test(error?.message)) reject(new Error(GONE));
            else if (error || said) reject(new Error(error?.message ?? said.exception?.description ?? said.text));
            else resolve(result.result.value);
            socket.close();
        };
    });
}

/** Where the webview can be asked. Nothing while it starts: the file is not there yet, kept locked or not whole. */
function debugPort(dir) {
    try {
        const [port, rest] = readFileSync(join(dir, "webview", "EBWebView", "DevToolsActivePort"), "utf8").split("\n");
        return rest === undefined ? null : port;
    } catch (error) {
        if (["ENOENT", "EBUSY", "EPERM", "EACCES"].includes(error.code)) return null;
        throw error;
    }
}

/** The page in that window, if there is one yet: of those whose host the title names, or else of all, the one at its place. */
async function pageIn({ dir, pid }, id) {
    const window = (await ask({ do: "windows", pid })).find((one) => one.id === id);
    if (!window) throw new Error("the window is gone");
    const port = debugPort(dir);
    if (!port) return null;
    // Nobody there: the file is still the one of a window closed just before.
    const answer = await fetch(`http://127.0.0.1:${port}/json/list`).catch(() => null);
    if (!answer) return null;
    const targets = await answer.json();
    const pages = targets.filter(({ type }) => type === "page");
    const named = pages.filter(({ url }) => URL.canParse(url) && window.title.includes(new URL(url).host || "\n"));
    const placed = await Promise.all((named.length > 0 ? named : pages).map(async ({ webSocketDebuggerUrl: address }) => {
        const [left, top] = await evaluate(address, "[screenX, screenY]").catch(() => [Infinity, Infinity]);
        return { address, distance: Math.hypot(left - window.left, top - window.top) };
    }));
    placed.sort((one, other) => one.distance - other.distance);
    return placed[0]?.address;
}

/** One process of a test copy tells the test user of itself and answers, as the library does on the other systems. */
function meet({ pid, name, command }) {
    const { dir, userPort } = copies.get(name) ?? {};
    if (!userPort) return;
    const socket = connect(userPort, "127.0.0.1");
    met.set(pid, socket);
    // A process of a case that is over. The lines' reader passes the same error on.
    socket.on("error", () => {});
    // The process may end while its answer is on its way.
    const say = (said) => socket.writable && socket.write(`${JSON.stringify(said)}\n`);
    const [, what = "tray"] = command.match(/^(?:"[^"]*"|\S+)\s+([a-z]+)/) ?? [];
    say({ process: what, pid });
    createInterface({ input: socket }).on("error", () => {}).on("line", async (line) => {
        const { id, ...question } = JSON.parse(line);
        try {
            if (question.do !== "script") return say({ id, value: await ask({ ...question, pid }) });
            const page = await pageIn({ dir, pid }, question.window);
            say({ id, value: page ? await evaluate(page, question.script) : null });
        } catch (error) {
            say(error.message === GONE ? { id, value: null } : { id, error: error.message });
        }
    });
}

let lastNotice = 0;

/** Windows does not say which program sent one, so each copy that runs hears of it: a case that waits for one has a game of its own. */
async function hearNotices(isFirst) {
    if (!existsSync(NOTIFICATIONS)) return;
    // Not at the top: Node warns of it on every system.
    const { DatabaseSync } = await import("node:sqlite");
    const database = new DatabaseSync(NOTIFICATIONS, { readOnly: true });
    try {
        const rows = database.prepare("SELECT Id, CAST(Payload AS TEXT) AS text FROM Notification WHERE Type = 'toast' AND Id > ? ORDER BY Id").all(lastNotice);
        for (const { Id, text } of rows) {
            lastNotice = Id;
            if (isFirst) continue;
            const unescape = (part) => part.replace(/&(lt|gt|quot|apos|#39|amp);/g, (_, sign) => ({ lt: "<", gt: ">", quot: '"', apos: "'", "#39": "'", amp: "&" })[sign]);
            const [title = "", ...body] = Array.from(text.matchAll(/<text[^>]*>([^<]*)<\/text>/g), ([, part]) => unescape(part));
            const notice = { title, body: body.filter(Boolean).join("\n") };
            for (const socket of new Set(met.values())) if (socket.writable) socket.write(`${JSON.stringify({ notice })}\n`);
        }
    } finally {
        database.close();
    }
}

async function look() {
    const processes = await ask({ do: "processes" });
    const pids = new Set(processes.map(({ pid }) => pid));
    for (const [pid, socket] of met) {
        if (pids.has(pid)) continue;
        socket.end();
        met.delete(pid);
    }
    for (const process of processes) if (!met.has(process.pid)) meet(process);
    await hearNotices(false);
}

export const windows = {
    async prepare(work) {
        const script = join(import.meta.dirname, "user-windows.ps1");
        const flags = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Prefix", PREFIX, "-Browser", join(work, "rundll32.exe")];
        hands = spawn("powershell", flags, { stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
        const lines = createInterface({ input: hands.stdout });
        await new Promise((resolve, reject) => {
            hands.once("exit", () => reject(new Error("the test user's part for Windows did not start")));
            lines.on("line", (line) => (line === "ready" ? resolve() : hear(line)));
        });
        await hearNotices(true);
        const again = () => look().catch(({ message }) => console.error(`looking at the windows: ${message}`)).then(() => setTimeout(again, LOOK_MS).unref());
        again();
        hands.unref();
        for (const pipe of [hands.stdin, hands.stdout]) pipe.unref?.();
    },
    environment({ work, dir, name, port, userPort }) {
        copies.set(name, { dir, userPort });
        mkdirSync(dir, { recursive: true });
        // Rust looks for a program beside its own first.
        if (!existsSync(join(dir, "rundll32.exe"))) copyFileSync(join(work, "rundll32.exe"), join(dir, "rundll32.exe"));
        const flags = [`--proxy-server=http://127.0.0.1:${port}`, "--ignore-certificate-errors", "--remote-debugging-port=0", "--remote-allow-origins=*"];
        return {
            WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: flags.join(" "),
            // Lootnap's test copies share one, and WebView2 opens none twice with different arguments.
            WEBVIEW2_USER_DATA_FOLDER: join(dir, "webview"),
            FAKE_STORE_USER_PORT: String(userPort),
        };
    },
    isLoaded: () => true,
    /** WebView2 asks Microsoft for its own settings. They are refused like all others. */
    isOwnHost: (host) => /\.(microsoft|skype|msn)\.com$/.test(host),
    picture(path) {
        return promisify(execFile)("powershell", ["-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.SystemInformation]::VirtualScreen
$image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$image.Save('${path}')`], { windowsHide: true });
    },
    forget: (name) => copies.delete(name),
    /** At the very end. */
    leave: () => hands?.kill(),
};
