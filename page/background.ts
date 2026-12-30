// Lootnap's own hidden page: runs upstream's background.ts, hands it the events a browser would, and tells Rust when it
// has nothing left to do.
import { browser } from "./background-browser";
import { call, hasCallsWaiting, lastCallAt, sayAlive, storeFetch } from "./host";
import { dropGift } from "./kept-codes";
import { storage } from "./background-storage";
import definition, { background } from "@/entrypoints/background.ts";
import { Platforms } from "@/entrypoints/enums/platforms.ts";
import { PRIME_MEMBERSHIP_KEY, recordLoginState, recordPrimeMembership } from "@/entrypoints/utils/loginState.ts";
import { LUNA_ORIGIN } from "@/entrypoints/utils/primeGamingApi.ts";

const IDLE_CHECK_MS = 500;
// Between two steps of upstream's that wait for no call. Longer waits, as for a claim tab outside a run, count as idle too:
// the run then goes on for as long as that tab is open.
const IDLE_AFTER_MS = 6_000;
// Far less than what Rust takes for a page that hangs (src/claim/background.rs).
const ALIVE_MS = 20_000;
// Upstream makes the same check when the browser starts, as it does with every scheduled run of Lootnap's.
const SAME_AS_STARTUP = ["checkFreeGames", "retryAfterOffline"];
const UNLOCK_ALARM = "epicUnlock";

type Start = { installed?: object; message?: object; redeemed: { message: object; sender: { url?: string } }[]; alarms: { name: string }[]; startup: boolean };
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

// Called by Rust once for each of the background's tabs, whoever closed it or whatever became of its page.
function tabRemoved(tabId: number): void {
    noteReceived();
    void browser.tabs.onRemoved.emit(tabId);
}

// Called by Rust, which sees Fab's answer. Not as `recheckLogins`, which leaves out a store that is recorded as signed in and
// asks others too.
function askFab(): void {
    noteReceived();
    background.recheckFabSignIn(null).catch((error: unknown) => console.error("[lootnap] Fab did not say whether the user is signed in:", error));
}

// Called by Rust. As upstream's `checkPrimeGaming`, which also lists the games and claims them: a sign-out that luna.amazon.com tells while the
// user has a site of their own that Lootnap may not ask proves nothing. `recheckLogins` records no sign-out at all.
async function askPrime(): Promise<void> {
    noteReceived();
    try {
        const origin = await background.lunaSiteOrigin();
        const { status } = await background.loadPrimeLookup(origin);
        if (status !== "signed-out") {
            await recordLoginState(Platforms.PrimeGaming, true);
            await recordPrimeMembership(status === "ok");
        } else if (origin !== LUNA_ORIGIN || !(await background.ungrantedLunaSite())) {
            await storage.setItem(`local:${PRIME_MEMBERSHIP_KEY}`, null);
            await call("primeSignedOut");
        }
    } catch (error: unknown) {
        console.error("[lootnap] Prime Gaming did not say whether the user is signed in:", error);
    }
}

Object.assign(globalThis, { __lootnap: { receive, storageChanged, tabRemoved, askFab, askPrime } });

function reportWhenIdle(): void {
    // A short call may begin and end between two looks. Upstream makes one every few seconds while a game picked on its card
    // waits for its turn, which is no run to it.
    busyAt = Math.max(busyAt, lastCallAt());
    if (Date.now() - busyAt < IDLE_AFTER_MS) isIdleReported = false;
    if (background.isRunInProgress || messagesOpen > 0 || hasCallsWaiting()) {
        busyAt = Date.now();
        isIdleReported = false;
    } else if (!isIdleReported && Date.now() - busyAt >= IDLE_AFTER_MS) {
        isIdleReported = true;
        void call("idle", { received });
    }
}

/** The codes redeemed in a store's window since the last run: upstream counts them and lists them as claimed. */
async function countRedeemed(redeemed: Start["redeemed"]): Promise<void> {
    for (const { message, sender } of redeemed) {
        await browser.runtime.onMessage.emit(message, sender);
        await call("redeemedCounted");
    }
}

async function start(): Promise<void> {
    const { installed, message, redeemed, alarms, startup }: Start = await call("start");
    await definition.main();
    if (installed) {
        // As in a browser, an error in its listener stops nothing else and does not bring the event back.
        await browser.runtime.onInstalled.emit(installed).catch((error: unknown) => console.error("[lootnap] onInstalled failed:", error));
        await call("installed");
    }
    // What it could not count is left to the next run.
    await countRedeemed(redeemed).catch((error: unknown) => console.error("[lootnap] a redeemed code was not counted:", error));
    if (message) await browser.runtime.onMessage.emit(message, {});
    const isUnlock = ({ name }: { name: string }) => name === UNLOCK_ALARM;
    for (const alarm of alarms.filter((alarm) => !isUnlock(alarm) && !SAME_AS_STARTUP.includes(alarm.name))) await browser.alarms.onAlarm.emit(alarm);
    if (startup) await browser.runtime.onStartup.emit();
    // Last, and not after a run: it blocks the ordinary check even when it finds its game no longer new, as after a night asleep.
    if (background.storeChecksThisRun > 0) return;
    for (const alarm of alarms.filter(isUnlock)) await browser.alarms.onAlarm.emit(alarm);
}

setInterval(sayAlive, ALIVE_MS);
start()
    .catch((error: unknown) => call("failed", { reason: String(error) }))
    .finally(() => {
        busyAt = Date.now();
        setInterval(reportWhenIdle, IDLE_CHECK_MS);
    });
