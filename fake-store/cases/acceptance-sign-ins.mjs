// Whether "Signed in" is true: a check with nothing to claim finds out where the user no longer is, and says so.

import { deepEqual, equal, ok } from "node:assert/strict";
import { HOUR, due } from "../made-up.mjs";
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
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, false);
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
        name: "signed in is true: not asked again within hours",
        async play({ app, server }) {
            const seen = { epic: Date.now() - HOUR };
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
];
