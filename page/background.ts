// Lootnap's own hidden page: runs upstream's background.ts, hands it the events a browser would, and tells Rust when it
// has nothing left to do.
import { browser } from "./background-browser";
import { call, hasCallsWaiting, sayAlive, storeFetch } from "./host";
import { dropGift, keepCode } from "./kept-codes";
import definition, { background } from "@/entrypoints/background.ts";

const IDLE_CHECK_MS = 500;
// Between two steps of upstream's that wait for no call. Longer waits, as for a claim tab outside a run, count as idle too:
// the run then goes on for as long as that tab is open.
const IDLE_AFTER_MS = 6_000;
// Far less than what Rust takes for a page that hangs (src/claim/background.rs).
const ALIVE_MS = 20_000;

type Start = { installed?: object; message?: object; alarms: { name: string }[]; startup: boolean };
type Incoming = { key: number; message: unknown; sender: { url?: string } };

// Calls from Rust, so it can tell an idle report that crossed with one.
let received = 0;
let messagesOpen = 0;
let busyAt = Date.now();
let isIdleReported = false;

globalThis.fetch = storeFetch;

function noteReceived(): void {
    received++;
    busyAt = Date.now();
    isIdleReported = false;
}

// Called by Rust: a store page's message, already checked, with the sender Rust knows it came from.
async function receive({ key, message, sender }: Incoming): Promise<void> {
    noteReceived();
    messagesOpen++;
    try {
        await dropGift(message, sender);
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
    noteReceived();
    void browser.storage.onChanged.emit(changes, "local");
}

// Called by Rust when a page is about to hand a code on (src/claim/codes.rs).
function codeHandedOn(code: Parameters<typeof keepCode>[0]): void {
    noteReceived();
    void keepCode(code);
}

Object.assign(globalThis, { __lootnap: { receive, storageChanged, codeHandedOn } });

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
    if (installed) {
        // As in a browser, an error in its listener stops nothing else and does not bring the event back.
        await browser.runtime.onInstalled.emit(installed).catch((error: unknown) => console.error("[lootnap] onInstalled failed:", error));
        await call("installed");
    }
    if (message) await browser.runtime.onMessage.emit(message, {});
    for (const alarm of alarms) await browser.alarms.onAlarm.emit(alarm);
    if (startup) await browser.runtime.onStartup.emit();
}

setInterval(sayAlive, ALIVE_MS);
start()
    .catch((error: unknown) => call("failed", { reason: String(error) }))
    .finally(() => {
        busyAt = Date.now();
        setInterval(reportWhenIdle, IDLE_CHECK_MS);
    });
