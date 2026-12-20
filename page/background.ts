// FGCD's own hidden page: runs upstream's background.ts, hands it the events a browser would, and tells Rust when it
// has nothing left to do.
import { browser } from "./background-browser";
import { call, hasCallsWaiting, storeFetch } from "./host";
import definition, { background } from "@/entrypoints/background.ts";

const IDLE_CHECK_MS = 500;
// Longer than the 3 s between upstream's looks at an open claim tab.
const IDLE_AFTER_MS = 6_000;

type Start = { installed?: object; message?: object; alarms: { name: string }[]; startup: boolean };
type Incoming = { key: number; message: unknown; sender: object };

// Calls from Rust, so it can tell an idle report that crossed with one.
let received = 0;
let messagesOpen = 0;
let busyAt = Date.now();
let isIdleReported = false;

globalThis.fetch = storeFetch;

// Called by Rust: a store page's message, already checked, with the sender Rust knows it came from.
async function receive({ key, message, sender }: Incoming): Promise<void> {
    received++;
    messagesOpen++;
    busyAt = Date.now();
    isIdleReported = false;
    try {
        const [value] = await browser.runtime.onMessage.emit(message, sender);
        await call("reply", { key, value });
    } catch (error: unknown) {
        await call("reply", { key, error: String(error) });
    } finally {
        messagesOpen--;
    }
}

// Called by Rust for every value that changed, whoever wrote it.
function storageChanged(changes: object): void {
    received++;
    busyAt = Date.now();
    isIdleReported = false;
    void browser.storage.onChanged.emit(changes, "local");
}

Object.assign(globalThis, { __fgcd: { receive, storageChanged } });

function reportWhenIdle(): void {
    if (background.isRunInProgress || messagesOpen > 0 || hasCallsWaiting()) {
        busyAt = Date.now();
        isIdleReported = false;
    } else if (!isIdleReported && Date.now() - busyAt >= IDLE_AFTER_MS) {
        isIdleReported = true;
        void call("idle", { received });
    }
}

async function start(): Promise<void> {
    const { installed, message, alarms, startup }: Start = await call("start");
    await definition.main();
    if (installed) await browser.runtime.onInstalled.emit(installed);
    if (message) await browser.runtime.onMessage.emit(message, {});
    for (const alarm of alarms) await browser.alarms.onAlarm.emit(alarm);
    if (startup) await browser.runtime.onStartup.emit();
}

start()
    .catch((error: unknown) => call("failed", { reason: String(error) }))
    .finally(() => {
        busyAt = Date.now();
        setInterval(reportWhenIdle, IDLE_CHECK_MS);
    });
