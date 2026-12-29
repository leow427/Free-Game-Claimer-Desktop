// How a page of the container's hears from Rust, which runs a script in Lootnap's own window for the same (src/web.rs). Only while the
// user can see the page: Lootnap then knows that somebody is there, and sends a notification when nobody is.
declare const __lootnapPage: string;

// On a computer that is connected to the server.
export const AWAY = "No connection to your server. Lootnap tries again by itself.";
const RETRY_MS = 2_000;
let source: EventSource | null = null;
let retry: ReturnType<typeof setTimeout>;
let build: string | null = null;
let tellConnected: (isConnected: boolean) => void;

// The first word of each connection. The server may have a newer Lootnap by now.
function hello(current: string): void {
    if (build !== null && build !== current) location.reload();
    build = current;
    tellConnected(true);
}

function listen(): void {
    clearTimeout(retry);
    if (document.hidden || source) return;
    source = new EventSource(`/events?${__lootnapPage}`);
    source.onmessage = ({ data }) => {
        const [name, ...args] = JSON.parse(data);
        if (name === "hello") hello(args[0]);
        // Not every page has something to do with everything.
        else (globalThis as any).__lootnap[name]?.(...args);
    };
    source.onerror = () => {
        stop();
        tellConnected(false);
        retry = setTimeout(tryAgain, RETRY_MS);
    };
}

function stop(): void {
    source?.close();
    source = null;
}

// An event stream does not say why it failed. The login may be over: then the web server sends the page there.
async function tryAgain(): Promise<void> {
    try {
        const { ok, type, status } = await fetch("/start.js", { redirect: "manual", cache: "no-store" });
        // 401: a connected computer was removed. Its window then says so.
        if (type === "opaqueredirect" || status === 401) return location.reload();
        if (ok) return listen();
    } catch {
        // The server is away.
    }
    retry = setTimeout(tryAgain, RETRY_MS);
}

// `told`: hears at each connection, and when one is lost.
export function follow(told: typeof tellConnected): void {
    tellConnected = told;
    document.addEventListener("visibilitychange", () => (document.hidden ? stop() : listen()));
    listen();
}
