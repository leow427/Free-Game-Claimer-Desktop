// Whether "Signed in" is true: a check with nothing to claim finds out where the user no longer is, and says so.

import { deepEqual, equal, ok } from "node:assert/strict";
import { setTimeout as wait } from "node:timers/promises";
import { Visitor } from "../browser.mjs";
import { HOUR, due, epicGame, rested } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";
import { until } from "../user.mjs";

const RUN_MS = 3 * 60_000;
// Neither a menu nor a window of Lootnap's own there: cases/page.mjs.
const isElsewhere = Boolean(process.env.LOOTNAP_CONTAINER);

const STORES = { epic: "epicLoggedIn", steam: "steamLoggedIn", gog: "gogLoggedIn", indiegala: "indieGalaLoggedIn", prime: "primeGamingLoggedIn", fab: "fabLoggedIn" };
/** Every store switched on, and signed in as far as Lootnap knows. GOG's own page was asked today already, which upstream does once a day. */
const allSignedIn = () => ({
    "local:steamCheck": true, "local:gogCheck": true, "local:indieGalaCheck": true, "local:primeGamingCheck": true, "local:fabCheck": true,
    "local:gogLastTabCheck": new Date().toISOString(),
    ...Object.fromEntries(Object.values(STORES).map((key) => [`local:${key}`, true])),
});
const recorded = (app) => Object.fromEntries(Object.entries(STORES).map(([id, key]) => [id, app.stored()[`local:${key}`] ?? null]));
const looks = (events) => events.filter(({ event }) => event === "sign_in_checked").map((line) => [line.store, line.signed_in]);
const isKnown = (app, isSignedIn) => Object.values(recorded(app)).every((value) => value === isSignedIn);
/** No check is due, and each store said an hour ago that the user is signed in. */
const believed = () => ({ ...rested(), ...allSignedIn(), "lootnap:signInsSeen": Object.fromEntries(Object.keys(STORES).map((id) => [id, Date.now() - HOUR])) });
const provenAfter = (app, since) => Object.values(app.stored()["lootnap:signInsSeen"] ?? {}).filter((at) => at >= since).length;
/** Amazon lists something at any time. Upstream takes a list without a word on the user's own claims for no answer. */
const CLAIMED_OFFER = { title: "Faded Atlas", slug: "faded-atlas-gog", id: "amzn1.pg.item.atlas", isClaimed: true };
/** Steam said three hours ago that the user is signed in. Since it refused an hour ago, nobody may ask it for most of a day. */
const refusedBySteam = () => ({
    ...rested(), "local:steamCheck": true, "local:steamLoggedIn": true, "local:steamRefusedAt": new Date(Date.now() - HOUR).toISOString(),
    "lootnap:signInsSeen": { steam: Date.now() - 3 * HOUR },
});
/** Since when Lootnap has a proof for every store, 0 if one is missing. */
const provenSince = (app) => Math.min(...Object.keys(STORES).map((id) => app.stored()["lootnap:signInsSeen"]?.[id] ?? 0));
/** None of the ordinary runs, which claim: opening the window is no wish to claim something. */
const claimRuns = (run) => run.events().filter(({ event, trigger }) => event === "claim_run_started" && ["scheduled", "claim now"].includes(trigger));
const STORE_HOSTS = ["store.epicgames.com", "store.steampowered.com", "www.gog.com", "freebies.indiegala.com", "luna.amazon.com", "www.fab.com"];
/** What the stores were asked from then on, whatever Lootnap's own log says of it. */
const visits = ({ requests }, since) => requests.filter(({ at, host }) => at > since && STORE_HOSTS.includes(host)).map(({ host, path }) => host + path);
/** Lootnap asks nobody twice within two minutes, however often it is opened. */
const oldEnough = (app) => until("a proof of more than two minutes ago", () => Date.now() - provenSince(app) > 130_000, RUN_MS, 1000);
/** Each store has answered, five of them over an hour ago and Epic half an hour ago. Meanwhile all of them have ended the user's sign-in. */
async function letAnHourPass(store, app) {
    await oldEnough(app);
    const age = (id) => (id === "epic" ? HOUR / 2 : HOUR + 60_000);
    app.store({ "lootnap:signInsSeen": Object.fromEntries(Object.keys(STORES).map((id) => [id, Date.now() - age(id)])) });
    store.signedIn.clear();
}
/** The user is there again: the five are asked, and Epic, which answered within the hour, is not. */
async function askedOnReturn(app, server, since) {
    await until("the five old answers to be new", () => Object.entries(recorded(app)).every(([id, isSignedIn]) => isSignedIn === (id === "epic")), 2 * RUN_MS, 500);
    deepEqual(visits(server, since).filter((page) => page.startsWith("store.epicgames.com")), []);
}
/** Epic ends a sign-in through Google after 8 hours. */
const endedWithGoogle = () => ({ ...due(), "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true });
/** What the log says of each: whether Google was the known way in, whether it worked, and why not. */
const renewals = (events) => {
    const [started, ended] = ["renewal_started", "renewal_ended"].map((name) => events.filter(({ event }) => event === name));
    return started.map(({ with_google }, index) => {
        const { renewed, reason } = ended[index] ?? {};
        return { with_google, renewed, ...(reason && { reason }) };
    });
};
const isRequestPage = ({ path }) => path === "/robots.txt";
const openedAt = ({ pages }, host) => pages.filter((page) => page.host === host && !isRequestPage(page)).length;

/** The stores' pages that were open beside each other for longer than one needs to go while the next is already there. */
function pairs({ pages }) {
    const shown = pages.filter((page) => !isRequestPage(page));
    const overlap = (one, other) => Math.min(one.until ?? Infinity, other.until ?? Infinity) - Math.max(one.from, other.from);
    return shown.flatMap((one, index) => shown.slice(index + 1).filter((other) => overlap(one, other) > 1000).map((other) => `${one.host} + ${other.host}`));
}

export const cases = [
    {
        name: "signed in is true: Epic ended it, and nothing is free",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:epicLoggedIn": true } });
            equal(app.stored()["local:epicLoggedIn"], false);
            deepEqual(looks(events), [["Epic Games", false]]);
            deepEqual(renewals(events), [{ with_google: false, renewed: false, reason: "not_with_google" }]);
            // The extension's own count, which leads to its hint that Epic keeps signing the user out.
            equal(app.stored()["local:epicSignOuts"]?.length, 1);
            ok(!events.some(({ event }) => event === "window_shown"), "a window came up");
        },
    },
    {
        name: "signed in is true: Epic ended it, and Google leads back in",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            store.isKnownToGoogle = true;
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true } });
            equal(app.stored()["local:epicLoggedIn"], true);
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, true);
            ok(store.signedIn.has("epic"));
        },
    },
    {
        name: "signed in is true: Epic's Google button opens its window a moment later",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, googleAsksMs: 3000 });
            const { events } = await app.run({ args: ["--scheduled"], storage: endedWithGoogle() });
            deepEqual(renewals(events), [{ with_google: true, renewed: true }]);
            equal(app.stored()["local:epicLoggedIn"], true);
        },
    },
    {
        name: "signed in is true: Epic's page is slow to say that Google led back in",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, headerMs: 8000 });
            const { events } = await app.run({ args: ["--scheduled"], storage: endedWithGoogle() });
            deepEqual(renewals(events), [{ with_google: true, renewed: true }]);
            equal(app.stored()["local:epicLoggedIn"], true);
        },
    },
    {
        name: "signed in is true: Google did not let the user in, and does the next time",
        isSlow: true,
        async play({ store, app }) {
            store.signedIn.delete("epic");
            const first = await app.run({ args: ["--scheduled"], storage: endedWithGoogle() });
            deepEqual(renewals(first.events), [{ with_google: true, renewed: false, reason: "popup_left_open" }]);
            const popups = first.events.filter(({ event }) => event === "popup_closed").map(({ site, by }) => [site, by]);
            deepEqual(popups, [["accounts.google.com", "window"]]);
            equal(app.stored()["local:epicLoggedIn"], false);
            store.isKnownToGoogle = true;
            const { events } = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual(renewals(events).at(-1), { with_google: true, renewed: true });
            equal(app.stored()["local:epicLoggedIn"], true);
            equal(app.stored()["local:epicSignOuts"]?.length, 1);
        },
    },
    {
        name: "signed in is true: once Google lets the user in at a later check, the waiting game is claimed in it",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            await app.run({ args: ["--scheduled"], storage: endedWithGoogle() });
            const second = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual(renewals(second.events), [{ with_google: true, renewed: false, reason: "popup_left_open" }]);
            deepEqual([app.stored()["lootnap:epicRenewalsFailed"], app.stored()["local:epicLoggedIn"], app.stored()["local:epicSignOuts"]?.length, store.orders], [2, false, 1, []]);
            store.isKnownToGoogle = true;
            const { summary, events } = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual(renewals(events), [{ with_google: true, renewed: true }]);
            equal(summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "signed in is true: a check that died while it signed in to Epic again, and the next one gets in",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, googleAsksMs: 60_000 });
            const isPressed = ({ events }) => events.some(({ event }) => event === "google_pressed");
            // The extension's own check of a signed-out Epic, every 12 hours, would hide that nobody tries again.
            const isChecked = { "local:epicSignInRecheckAt": new Date(Date.now() - 3 * HOUR).toISOString() };
            await app.run({ args: ["--scheduled"], storage: { ...endedWithGoogle(), ...isChecked }, when: isPressed, then: app.kill });
            deepEqual(store.orders, []);
            store.googleAsksMs = 0;
            const { summary, events } = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual(renewals(events).at(-1), { with_google: true, renewed: true });
            equal(summary, "claimed: Lantern Keeper");
            equal(app.stored()["local:epicLoggedIn"], true);
            ok((app.stored()["local:epicSignOuts"]?.length ?? 0) <= 1, "one sign-out counted twice");
        },
    },
    {
        name: "signed in is true: signing in with Google once more, while Epic is slow to say who is there",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, headerMs: 8000 });
            const since = Date.now();
            // From before Lootnap wrote down that it was Google.
            const run = app.start(["signin", "epic"], { "local:epicLoggedIn": true });
            const window = await app.user.window("Sign in to Epic Games");
            await app.user.click(window, "Sign in with Google");
            await app.user.window("Signed in to Epic Games. This window closes by itself.", 60_000);
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:epicLoggedIn"], app.stored()["lootnap:epicSignedInWithGoogle"]], [true, true]);
            ok(app.stored()["lootnap:signInsSeen"]?.epic >= since, "no proof");
        },
    },
    {
        name: "signed in is true: a slow sign-in to Fab leaves it known that Epic's was through Google",
        async play({ store, app }) {
            store.signedIn.delete("fab");
            store.fabLateMs = 30_000;
            const run = app.start(["signin", "fab"], { "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true });
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:fabLoggedIn"], app.stored()["lootnap:epicSignedInWithGoogle"]], [true, true]);
        },
    },
    {
        name: "signed in is true: Epic has no account for Google's, so the password is the way in",
        isSlow: true,
        async play({ store, app }) {
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, isGoogleStranger: true });
            const run = app.start(["signin", "epic"], { "local:epicLoggedIn": false });
            const window = await app.user.window("Sign in to Epic Games");
            await app.user.click(window, "Sign in with Google");
            await app.user.reads(window, "no Epic Games account for that Google account");
            // Up to 40 s after Google's popup it could be Google's sign-in, with an Epic that is slow. Lootnap's clock may be 2 s behind.
            await wait(50_000);
            await app.user.type(window, "Email Address", ACCOUNT.email);
            await app.user.type(window, "Password", ACCOUNT.password);
            await app.user.click(window, "Continue");
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:epicLoggedIn"], app.stored()["lootnap:epicSignedInWithGoogle"]], [true, false]);
        },
    },
    {
        name: "signed in is true: after enough failures Epic is left alone until the user signs in",
        async play({ store, app, server }) {
            store.signedIn.delete("epic");
            store.isKnownToGoogle = true;
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...endedWithGoogle(), "local:epicLoggedIn": false, "lootnap:epicRenewalsFailed": 4 } });
            // The extension still asks Epic for its free games.
            deepEqual([looks(events), renewals(events), visits(server, 0).filter((page) => page.startsWith("www.epicgames.com"))], [[], [], []]);
            equal(app.stored()["local:epicLoggedIn"], false);
        },
    },
    {
        name: "signed in is true: every store ended it",
        isSlow: true,
        async play({ store, app, server }) {
            store.signedIn.clear();
            await app.run({ args: ["--scheduled"], storage: { ...due(), ...allSignedIn() } });
            deepEqual(recorded(app), { epic: false, steam: false, gog: false, indiegala: false, prime: false, fab: false });
            deepEqual(pairs(server), []);
        },
    },
    {
        name: "signed in is true: Fab's own page brings its sign-in back",
        async play({ store, app }) {
            store.signedIn.delete("fab");
            store.isFabRenewedByItsPage = true;
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:epicLoggedIn": true, "local:fabCheck": true, "local:fabLoggedIn": true } });
            equal(app.stored()["local:fabLoggedIn"], true);
            deepEqual(looks(events).filter(([store]) => store === "Fab"), [["Fab", true]]);
        },
    },
    {
        name: "signed in is true: Fab's security check is no sign-out",
        async play({ store, app }) {
            store.signedIn.delete("fab");
            store.isFabChecking = true;
            const seen = { fab: Date.now() - 6 * HOUR };
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:fabCheck": true, "local:fabLoggedIn": true, "lootnap:signInsSeen": seen } });
            equal(app.stored()["local:fabLoggedIn"], true);
            deepEqual(looks(events), [["Fab", null]]);
        },
    },
    {
        name: "signed in is true: Fab ended it, and its page never finishes loading",
        async play({ store, app }) {
            store.signedIn.delete("fab");
            store.isFabEndless = true;
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:fabCheck": true, "local:fabLoggedIn": true } });
            equal(app.stored()["local:fabLoggedIn"], false);
            deepEqual(looks(events), [["Fab", false]]);
        },
    },
    {
        name: "signed in is true: Epic ended it after Lootnap had stopped believing it",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            await app.run({ args: ["--scheduled"], storage: { ...due(), "local:epicLoggedIn": null, "lootnap:signInsSeen": { epic: Date.now() - 60 * HOUR } } });
            equal(app.stored()["local:epicLoggedIn"], false);
            equal(app.stored()["local:epicSignOuts"]?.length, 1);
        },
    },
    {
        name: "signed in is true: nobody is asked to sign in after a weekend asleep",
        isElsewhere,
        async play({ app }) {
            const since = Date.now();
            app.start([], { ...due(), "local:epicLoggedIn": true, "lootnap:signInsSeen": { epic: since - 60 * HOUR }, "lootnap:sessionsOf": app.sessionsOf });
            const shown = new Set();
            await until("a new proof that Epic knows the user", () => {
                const stored = app.stored();
                shown.add(stored["local:epicLoggedIn"]);
                return stored["lootnap:signInsSeen"]?.epic >= since;
            }, RUN_MS);
            deepEqual([...shown], [true]);
        },
    },
    {
        name: "signed in is true: still signed in everywhere",
        isSlow: true,
        async play({ store, app, server }) {
            const since = Date.now();
            await app.run({ args: ["--scheduled"], storage: { ...due(), ...allSignedIn() } });
            deepEqual(recorded(app), { epic: true, steam: true, gog: true, indiegala: true, prime: true, fab: true });
            // What a store's list has shown already costs no page.
            deepEqual(["store.steampowered.com", "www.gog.com", "freebies.indiegala.com"].map((host) => openedAt(server, host)), [0, 0, 0]);
            const seen = app.stored()["lootnap:signInsSeen"];
            deepEqual(Object.keys(seen).toSorted(), Object.keys(STORES).toSorted());
            ok(Object.values(seen).every((at) => at >= since && at <= Date.now()), JSON.stringify(seen));
            deepEqual(pairs(server), []);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "signed in is true: not asked again within minutes",
        async play({ app, server }) {
            const seen = { epic: Date.now() - HOUR / 6 };
            const { events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:epicLoggedIn": true, "lootnap:signInsSeen": seen } });
            deepEqual([looks(events), openedAt(server, "store.epicgames.com")], [[], 0]);
            equal(app.stored()["local:epicLoggedIn"], true);
        },
    },
    {
        name: "signed in is true: nobody is asked for a store they never used",
        async play({ store, app, server }) {
            store.signedIn.clear();
            const { events } = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual([looks(events), openedAt(server, "store.epicgames.com")], [[], 0]);
            equal(app.stored()["local:epicLoggedIn"] ?? null, null);
        },
    },
    {
        name: "signed in is true: the user hears of it",
        isElsewhere,
        async play({ store, app }) {
            store.signedIn.delete("epic");
            app.start([], { ...due(), "local:epicLoggedIn": true, "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            // The app starts the check that is due by itself.
            await until("Epic Games signed out in the menu", async () => (await app.user.menu()).some(({ label }) => label.includes("Signed out, choose Sign in: Epic Games")), RUN_MS, 1000);
            await app.user.reads(main, "Epic Games: you're not signed in, so Lootnap can't claim its free games.");
            await app.show("signed out in the main window");
        },
    },
    {
        name: "signed in is true: opening the window asks every store, and each one has ended it",
        isElsewhere,
        isSlow: true,
        async play({ store, app, server }) {
            store.signedIn.clear();
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            await until("every store signed out", () => isKnown(app, false), 2 * RUN_MS, 500);
            await until("no store with \"Signed in\" in the window", async () => !(await app.user.read(main)).includes("Signed in"), 10_000);
            await app.show("signed out of every store");
            deepEqual([claimRuns(run), pairs(server), store.orders], [[], [], []]);
        },
    },
    {
        name: "signed in is true: opening the window asks every store, and each one still knows the user",
        isElsewhere,
        isSlow: true,
        async play({ store, app, server }) {
            const since = Date.now();
            store.games = [];
            store.offers = [CLAIMED_OFFER];
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            // What the window says of a store before that is an hour old. Its text is read first: a proof that comes meanwhile is no excuse.
            await until("a new proof for every store", async () => {
                const text = await app.user.read(main);
                const proven = provenAfter(app, since);
                ok(text.split("Signed in").length - 1 <= proven, `${proven} have answered, and the window says: ${text.slice(0, 900)}`);
                return proven === Object.keys(STORES).length;
            }, 2 * RUN_MS, 200);
            await app.user.reads(main, "Signed in");
            ok(isKnown(app, true), JSON.stringify(recorded(app)));
            deepEqual([claimRuns(run), pairs(server), store.orders], [[], [], []]);
        },
    },
    {
        name: "signed in is true: the open window asks nobody again, and the next opening asks every store",
        isElsewhere,
        isSlow: true,
        async play({ store, app, server }) {
            const since = Date.now();
            store.offers = [CLAIMED_OFFER];
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            await until("a first proof for every store", () => provenSince(app) >= since, 2 * RUN_MS, 500);
            // The run that asked them ends within seconds. After that the owner wants no further one while the window stays open (Dec 30 2026).
            await wait(20_000);
            const quietSince = Date.now();
            await wait(5.5 * 60_000);
            deepEqual(visits(server, quietSince), []);
            await app.user.reads(main, "Signed in");
            store.signedIn.clear();
            await app.user.close(main);
            await app.user.gone("Lootnap");
            await app.user.choose("Open Lootnap");
            const again = await app.user.window("Lootnap", 60_000);
            await until("every store signed out", () => isKnown(app, false), 2 * RUN_MS, 500);
            await until("no store with \"Signed in\" in the window", async () => !(await app.user.read(again)).includes("Signed in"), 10_000);
            deepEqual(claimRuns(run), []);
        },
    },
    {
        name: "signed in is true: coming back to the open window after an hour asks again, and no clock does",
        isElsewhere,
        // Another case's window that closes gives this one the focus, as if the user came back.
        isAlone: true,
        isSlow: true,
        async play({ store, app, server }) {
            const since = Date.now();
            store.offers = [CLAIMED_OFFER];
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            await until("a first proof for every store", () => provenSince(app) >= since, 2 * RUN_MS, 500);
            await letAnHourPass(store, app);
            const quietSince = Date.now();
            await wait(90_000);
            deepEqual(visits(server, quietSince), []);
            await app.user.leave(main);
            await app.user.gone("Lootnap");
            await wait(3000);
            await app.user.comeBack(main);
            await app.user.window("Lootnap");
            await askedOnReturn(app, server, quietSince);
            await until("the five without \"Signed in\" in the window", async () => (await app.user.read(main)).split("Signed in").length <= 2, 10_000);
            deepEqual([claimRuns(run), pairs(server)], [[], []]);
        },
    },
    {
        name: "signed in is true: a click waits for no look",
        isElsewhere,
        async play({ store, app }) {
            // Its renewal alone takes a minute.
            store.signedIn.delete("epic");
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            await until("a look that is going on", () => run.events().some(({ event }) => event === "renewal_started"), RUN_MS);
            const clicked = Date.now();
            await app.user.click(main, "Claim now");
            await until("the claim run", () => claimRuns(run).length > 0, 15_000);
            ok(Date.now() - clicked < 15_000);
        },
    },
    {
        name: "signed in is true: a store that may not be asked is not called signed in",
        isElsewhere,
        asksNobody: true,
        async play({ app, server }) {
            app.start([], { ...refusedBySteam(), "lootnap:sessionsOf": app.sessionsOf });
            const main = await app.user.window("Lootnap", 60_000);
            const seen = [];
            const steam = async () => (await app.user.read(main)).match(/Steam (Signed in|Sign in|Checking…|No answer lately)/)?.[1];
            for (const end = Date.now() + 20_000; Date.now() < end; await wait(200)) seen.push(await steam());
            // Upstream's window has "Sign in" for the moment before it has read its values.
            ok(!seen.includes("Signed in"), [...new Set(seen)].join());
            equal(seen.at(-1), "No answer lately");
            ok(!(await app.user.menu()).some(({ label, items }) => [label, ...(items ?? []).map((item) => item.label)].includes("Steam (signed in)")));
            // For what claims, nothing has changed.
            deepEqual([app.stored()["local:steamLoggedIn"], openedAt(server, "store.steampowered.com")], [true, 0]);
        },
    },
    {
        name: "signed in is true: the server's page says that a store gave no answer",
        isElsewhere: !isElsewhere,
        asksNobody: true,
        isAlone: true,
        async play({ app }) {
            app.start([], { ...refusedBySteam(), "lootnap:sessionsOf": app.sessionsOf });
            const visitor = await Visitor.arrive(app, {});
            try {
                await visitor.signIn();
                await visitor.reads("No answer lately", 60_000);
                await wait(5_000);
                const text = (await visitor.page.locator("body").innerText()).replace(/\s+/g, " ");
                ok(!/Steam:? Signed in/i.test(text), text.slice(0, 900));
            } finally {
                await visitor.leave();
            }
        },
    },
    {
        name: "signed in is true: opening the server's page asks every store, with no computer connected",
        isElsewhere: !isElsewhere,
        isAlone: true,
        isSlow: true,
        async play({ store, app, server }) {
            store.signedIn.clear();
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const visitor = await Visitor.arrive(app, {});
            try {
                await visitor.signIn();
                await until("every store signed out", () => isKnown(app, false), 2 * RUN_MS, 500);
                await until("no store with \"Signed in\" on the page", async () => !(await visitor.page.locator("body").innerText()).includes("Signed in"), 10_000);
                await visitor.picture("signed out of every store");
                deepEqual([claimRuns(run), pairs(server), store.orders], [[], [], []]);
            } finally {
                await visitor.leave();
            }
        },
    },
    {
        name: "signed in is true: coming back to the server's open page after an hour asks again, and no clock does",
        isElsewhere: !isElsewhere,
        isAlone: true,
        isSlow: true,
        async play({ store, app, server }) {
            const since = Date.now();
            store.offers = [CLAIMED_OFFER];
            const run = app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const visitor = await Visitor.arrive(app, {});
            try {
                await visitor.signIn();
                await until("a first proof for every store", () => provenSince(app) >= since, 2 * RUN_MS, 500);
                await letAnHourPass(store, app);
                const quietSince = Date.now();
                await wait(90_000);
                deepEqual(visits(server, quietSince), []);
                await visitor.look(false);
                await wait(3000);
                await visitor.look(true);
                await askedOnReturn(app, server, quietSince);
                const text = () => visitor.page.locator("body").innerText();
                await until("the five without \"Signed in\" on the page", async () => (await text()).split("Signed in").length <= 2, 10_000);
                deepEqual([claimRuns(run), pairs(server)], [[], []]);
            } finally {
                await visitor.leave();
            }
        },
    },
    {
        name: "signed in is true: opening the window of a connected computer asks the stores on its server",
        isElsewhere: !isElsewhere,
        isAlone: true,
        isSlow: true,
        async play({ store, app }) {
            const since = Date.now();
            store.offers = [CLAIMED_OFFER];
            app.start([], { ...believed(), "lootnap:sessionsOf": app.sessionsOf });
            const visitor = await Visitor.arrive(app, {});
            const computer = await app.another();
            const { user } = computer;
            try {
                await visitor.signIn();
                await visitor.button("Add a computer").click();
                const link = await visitor.page.locator(".computer-link input").inputValue();
                computer.start([], rested());
                const window = await user.window("Lootnap", 60_000);
                await user.click(window, "Use a Lootnap server");
                await user.type(window, "Link from the server's page", link);
                await user.click(window, "Connect");
                await user.reads(window, "does the claiming", 60_000);
                await until("a first proof for every store", () => provenSince(app) >= since, 2 * RUN_MS, 500);
                await user.reads(window, "Signed in");
                // Only the computer's window is left to look at.
                await visitor.leave();
                await oldEnough(app);
                store.signedIn.clear();
                await user.close(window);
                await user.gone("Lootnap");
                await user.choose("Open Lootnap");
                const again = await user.window("Lootnap", 60_000);
                await until("every store signed out", () => isKnown(app, false), 2 * RUN_MS, 500);
                await until("no store with \"Signed in\" in the window", async () => !(await user.read(again)).includes("Signed in"), 10_000);
                ok(![...user.processes].some(({ name }) => name === "claim"), "the computer asked the stores itself");
            } catch (error) {
                console.error(await user.describe());
                throw error;
            } finally {
                await visitor.leave();
                await computer.stop();
                await computer.remove();
            }
        },
    },
];
