// The only way between a store page and lootnap's Rust side (src/pages.rs). Rust evaluates `exchange` and `execute` on
// the handle installed here; the page gets no app command to call, and no `browser` or `chrome` global.
// Everything here runs in the page's own JavaScript world, so Rust treats all it reads as untrusted.

import { toJson } from "./json";

export type Registration = { id: string; matches: string[]; allFrames: boolean };

// Declared by the wrapper Rust puts around this bundle. The names and secrets are new for each run.
declare const __lootnapConfig: {
    handle: string;
    secret: string;
    // Marks messages between this bundle's copies in a page and in its frame.
    frameToken: string;
    // The content scripts that may run here, as upstream's background registered them.
    scripts: Registration[];
    // A window the user signs in at, where no background asks the page whether they are signed in.
    asksSignIn: boolean;
};

// `page` and `id` together name an entry for good: Rust acts on each once and then acknowledges it.
type Entry = { page: string; id: number; url: string; kind: string; [field: string]: unknown };
type Answer = { page: string; id: number; value?: unknown; error?: string };
type Item =
    | { kind: "answer"; answer: Answer }
    | { kind: "message"; n: number; message: unknown }
    | { kind: "fetch"; n: number; url: string; init: RequestInit }
    | { kind: "run"; script: string };
type ContentListener = (message: unknown, sender: object, sendResponse: () => void) => unknown;

const UNSENT_KEY = "lootnap.unsent";
const FETCH_TIMEOUT_MS = 60_000;

// Taken at document start, before the store's scripts run, so a page script swapping them later changes nothing here.
const { parse } = JSON;
const pageFetch = window.fetch.bind(window);
const isTop = window === window.top;

const page = crypto.randomUUID();
const waiting = new Map<number, { resolve: (value: unknown) => void; reject: (error: Error) => void }>();
const listeners: ContentListener[] = [];
// The numbers of the messages and requests this page took: Rust sends one again when the reply to it was late.
const taken = new Set<number>();
const frames = new Map<string, { source: Window; origin: string }>();
let outbox: Entry[] = [];
let lastId = 0;
let isLeaving = false;
// Where a frame's copy finds the page's copy.
let topOrigins: string[] = [];

export const scripts = (): Registration[] => __lootnapConfig.scripts;
export const asksSignIn = (): boolean => __lootnapConfig.asksSignIn;

export function addContentListener(listener: ContentListener): void {
    listeners.push(listener);
}

function push(kind: string, fields: Record<string, unknown>): number {
    const id = ++lastId;
    const entry: Entry = { ...fields, page, id, url: location.href, kind };
    if (isTop) {
        outbox.push(entry);
        if (isLeaving) keepUnsent();
    } else {
        for (const origin of topOrigins) window.top!.postMessage({ token: __lootnapConfig.frameToken, entry }, origin);
    }
    return id;
}

// A request Rust answers by its id: extension messages and storage calls.
export function request(kind: string, fields: Record<string, unknown>): Promise<unknown> {
    return new Promise((resolve, reject) => waiting.set(push(kind, fields), { resolve, reject }));
}

// Rust reads the outbox a few times a second, so what a page sends as it goes away is sent by the next page of the
// same origin in this tab.
// shortcut: what it says last is lost when the tab goes on to another host, keep it in Rust when a store is seen to do that.
function keepUnsent(): void {
    try {
        const unsent = outbox.filter(({ kind }) => ["message", "storageSet", "executed"].includes(kind));
        if (unsent.length > 0) sessionStorage.setItem(UNSENT_KEY, toJson(unsent));
    } catch {
        // The page blocks storage: lost, as a browser may lose it too.
    }
}

function takeUnsent(): Entry[] {
    try {
        const unsent = parse(sessionStorage.getItem(UNSENT_KEY) ?? "[]");
        sessionStorage.removeItem(UNSENT_KEY);
        return Array.isArray(unsent) ? unsent : [];
    } catch {
        return [];
    }
}

function settle({ id, value, error }: Answer): void {
    const request = waiting.get(id);
    waiting.delete(id);
    if (error === undefined) request?.resolve(value);
    else request?.reject(new Error(error));
}

function answer(answer: Answer): void {
    // An answer to a page that has gone must not settle the next page's request of the same number.
    if (answer.page === page) return settle(answer);
    const frame = frames.get(answer.page);
    frame?.source.postMessage({ token: __lootnapConfig.frameToken, answer }, frame.origin);
}

async function fetchForBackground(n: number, url: string, init: RequestInit): Promise<void> {
    try {
        const response = await pageFetch(url, { ...init, signal: AbortSignal.timeout(FETCH_TIMEOUT_MS) });
        const { type, status, statusText } = response;
        push("fetched", { n, value: { type, status, statusText, url: response.url, headers: [...response.headers], body: await response.text() } });
    } catch (error: unknown) {
        push("fetched", { n, error: String(error) });
    }
}

// The background's scripting.executeScript with a function: upstream's own, run in the page as a browser would.
// A plain result goes back at once, since the function may have just sent the page elsewhere.
function execute(secret: string, n: number, func: (...args: unknown[]) => unknown, args: unknown[]): string | null {
    if (secret !== __lootnapConfig.secret) return null;
    try {
        const result = func(...args);
        if (!(result instanceof Promise)) return toJson({ value: result ?? null });
        result.then(
            (value) => push("executed", { n, value: value ?? null }),
            (error: unknown) => push("executed", { n, error: String(error) }),
        );
        return toJson({ pending: true });
    } catch (error: unknown) {
        return toJson({ error: String(error) });
    }
}

function exchange(secret: string, json: string, runScript: (id: string) => void): string | null {
    if (secret !== __lootnapConfig.secret) return null;
    const { ack, items } = parse(json) as { ack: [string, number][]; items: Item[] };
    outbox = outbox.filter((entry) => !ack.some(([from, id]) => entry.page === from && entry.id === id));
    const delivered: number[] = [];
    for (const item of items) {
        if (item.kind === "answer") answer(item.answer);
        else if (item.kind === "run") runScript(item.script);
        else if (taken.has(item.n)) {
            if (item.kind === "message") delivered.push(item.n);
        } else if (item.kind === "fetch") {
            taken.add(item.n);
            void fetchForBackground(item.n, item.url, item.init);
        } else if (listeners.length > 0) {
            taken.add(item.n);
            delivered.push(item.n);
            for (const listener of listeners) {
                try {
                    listener(item.message, {}, () => undefined);
                } catch (error: unknown) {
                    console.error("[lootnap] The content script's message listener failed:", error);
                }
            }
        }
    }
    // A JSON string, so the webview hands Rust exactly what was built here.
    return toJson({ entries: outbox, delivered, listening: listeners.length > 0 });
}

const originsOf = (script: Registration): string[] => [...new Set(script.matches.map((pattern) => new URL(pattern.replace(/\*/g, "")).origin))];

export function installHandle(runScript: (id: string) => void): void {
    if (!isTop) {
        topOrigins = scripts().filter((script) => script.allFrames).flatMap(originsOf);
        window.addEventListener("message", ({ source, data }) => {
            if (source === window.top && data?.token === __lootnapConfig.frameToken && data.answer?.page === page) settle(data.answer);
        });
        return;
    }
    outbox = takeUnsent();
    window.addEventListener("pagehide", () => {
        isLeaving = true;
        keepUnsent();
    });
    window.addEventListener("pageshow", () => {
        isLeaving = false;
    });
    const frameOrigins = scripts().filter((script) => script.allFrames).flatMap(originsOf);
    if (frameOrigins.includes(location.origin)) {
        window.addEventListener("message", ({ source, origin, data }) => {
            const entry = data?.entry;
            if (source === window || data?.token !== __lootnapConfig.frameToken || !frameOrigins.includes(origin)) return;
            if (typeof entry?.url !== "string" || !entry.url.startsWith(`${origin}/`)) return;
            frames.set(entry.page, { source: source as Window, origin });
            outbox.push(entry);
        });
    }
    // Not writable, enumerable or configurable, and useless without the secret.
    const handle = Object.freeze({ exchange: (secret: string, json: string) => exchange(secret, json, runScript), execute });
    Object.defineProperty(window, __lootnapConfig.handle, { value: handle });
}
