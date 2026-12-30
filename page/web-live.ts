// How a page of the container's hears from Rust, which runs a script in Lootnap's own window for the same (src/web.rs). Only while the
// user can see the page: Lootnap then knows that somebody is there, and sends a notification when nobody is.
declare const __lootnapPage: string;

// On a computer that is connected to the server.
export const AWAY = "No connection to your server, so this may be out of date. Lootnap tries again by itself.";
const RETRY_MS = 2_000;
const LOOK_MS = 1_000;
// The server says something every second (PULSE in src/web.rs). A connection whose other end is gone without a word looks open for minutes.
const SILENCE_MS = 20_000;
// For the first word. After it the page says that there is no connection, but still waits.
const HELLO_MS = 2_500;
// Between two looks: no timer runs while the computer sleeps.
const SLEPT_MS = 5_000;
const ANSWER_MS = 10_000;
let source: EventSource | null = null;
let isGreeted = false;
let isAway = false;
let heardAt = 0;
let lookedAt = 0;
let retry: ReturnType<typeof setTimeout>;
let build: string | null = null;
let tellConnected: (isConnected: boolean) => void;
let tellAwake: () => void;

// The first word of each connection. The server may have a newer Lootnap by now.
function hello(current: string): void {
    if (build !== null && build !== current) location.reload();
    build = current;
    isGreeted = true;
    isAway = false;
    tellConnected(true);
}

// Once: a screen reader would say it again.
function away(): void {
    if (!isAway) tellConnected(false);
    isAway = true;
}

function listen(): void {
    clearTimeout(retry);
    if (document.hidden || source) return;
    isGreeted = false;
    heardAt = lookedAt = Date.now();
    source = new EventSource(`/events?${__lootnapPage}`);
    source.onmessage = ({ data }) => {
        heardAt = Date.now();
        const [name, ...args] = JSON.parse(data);
        if (name === "hello") hello(args[0]);
        // Not every page has something to do with everything.
        else (globalThis as any).__lootnap[name]?.(...args);
    };
    source.onerror = lose;
}

function lose(): void {
    stop();
    away();
    retry = setTimeout(tryAgain, RETRY_MS);
}

function look(): void {
    const now = Date.now();
    const hasSlept = now - lookedAt >= SLEPT_MS;
    lookedAt = now;
    // Nobody is back at a page that cannot be seen, and a browser slows its timers down.
    if (document.hidden) return;
    if (hasSlept) {
        stop();
        listen();
        tellAwake();
    } else if (!source) return;
    else if (now - heardAt >= SILENCE_MS) lose();
    else if (!isGreeted && now - heardAt >= HELLO_MS) away();
}

function stop(): void {
    source?.close();
    source = null;
}

// An event stream does not say why it failed. The login may be over: then the web server sends the page there.
async function tryAgain(): Promise<void> {
    try {
        const { ok, type, status } = await fetch("/start.js", { redirect: "manual", cache: "no-store", signal: AbortSignal.timeout(ANSWER_MS) });
        // 401: a connected computer was removed. Its window then says so.
        if (type === "opaqueredirect" || status === 401) return location.reload();
        if (ok) return listen();
    } catch {
        // The server is away.
    }
    retry = setTimeout(tryAgain, RETRY_MS);
}

// `told`: hears at each connection, and when one is lost. `awake`: when the computer has slept with the page in front.
export function follow(told: typeof tellConnected, awake: typeof tellAwake = () => undefined): void {
    tellConnected = told;
    tellAwake = awake;
    document.addEventListener("visibilitychange", () => (document.hidden ? stop() : listen()));
    setInterval(look, LOOK_MS);
    listen();
}
