// The background page's calls to Rust (src/claim.rs), over the app's own URL scheme. Rust answers only this page.
import { toJson } from "./json";

const nativeFetch = globalThis.fetch.bind(globalThis);
let callsWaiting = 0;
let calledAt = 0;

export const hasCallsWaiting = (): boolean => callsWaiting > 0;

// The last call that was work to do: saying that there is none is not.
export const lastCallAt = (): number => calledAt;

// `path`: who answers it. The window of a computer that is connected to a server has two (src/server/tunnel.rs).
export async function call<T = any>(op: string, args: Record<string, unknown> = {}, path = "/call"): Promise<T> {
    callsWaiting++;
    if (op !== "idle") calledAt = Date.now();
    try {
        const response = await nativeFetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: toJson({ op, ...args }) });
        // To the login: the one for the container's page is over. The page asks for it when it loads.
        if (response.redirected) location.reload();
        const { value, error } = await response.json();
        if (error !== undefined) throw new Error(error);
        return value;
    } finally {
        callsWaiting--;
    }
}

// Not one of the calls that count as work to do.
export const sayAlive = (): void => void nativeFetch("/call", { method: "POST", body: toJson({ op: "alive" }) }).catch(() => undefined);

type StoreAnswer = { type: ResponseType; status: number; statusText: string; url: string; headers: [string, string][]; body: string };

// Upstream's background reaches the stores with the rights of an extension. Here Rust has a page of that store's own
// make the request, so it carries the store's cookies and needs no CORS.
export async function storeFetch(input: RequestInfo | URL, init: RequestInit = {}): Promise<Response> {
    const { signal, method, body, credentials, redirect, cache } = init;
    signal?.throwIfAborted();
    const url = input instanceof Request ? input.url : String(input);
    const request = call<StoreAnswer>("fetch", {
        url,
        // An extension's request carries no cookies unless it asks; one from the store's own page would.
        init: { method, body, credentials: credentials === "include" ? "include" : "omit", redirect, cache, headers: [...new Headers(init.headers)] },
    }).catch((error: unknown) => {
        // What a browser's fetch throws when there is no answer.
        throw new TypeError(`fetch failed: ${error instanceof Error ? error.message : error}`);
    });
    const aborted = new Promise<never>((_, reject) => signal?.addEventListener("abort", () => reject(signal.reason), { once: true }));
    const answer = await Promise.race([request, aborted]);
    if (answer.type === "opaqueredirect") {
        // A redirect that upstream asked not to follow. No script can construct one: its status is 0.
        const values = { type: answer.type, status: 0, ok: false, url: answer.url };
        return Object.defineProperties(new Response(null), Object.fromEntries(Object.entries(values).map(([name, value]) => [name, { value }])));
    }
    const response = new Response([204, 205, 304].includes(answer.status) ? null : answer.body, answer);
    return Object.defineProperty(response, "url", { value: answer.url });
}
