// Whole runs over more than one store, and what goes wrong around a claim.

import { deepEqual, equal, ok } from "node:assert/strict";
import { HOUR, due, epicGame, freebie } from "../made-up.mjs";

/** Upstream asks the stores at the same time, so the game of either may come first in the summary. This puts it in alphabetical order. */
const sorted = (summary) => summary.split("; ").map((part) => {
    const [result, titles] = part.split(": ");
    return `${result}: ${titles?.split(", ").toSorted().join(", ")}`;
}).toSorted().join("; ");

export const cases = [
    {
        name: "scheduled runs",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper"), epicGame("Moss and Iron")];
            store.freebies = [freebie("Paper Harbor")];
            const first = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual(first.claimed, ["Lantern Keeper", "Paper Harbor"]);
            ok(first.summary.includes("saved for a later check: Moss and Iron"), first.summary);
            ok(!first.events.some(({ event }) => event === "window_shown"));
            const later = { ...due(), "lootnap:lastEpicCheckout": Date.now() - 7 * HOUR };
            deepEqual((await app.run({ args: ["--scheduled"], storage: later })).claimed, ["Moss and Iron"]);
            deepEqual(store.orders.toSorted(), ["lantern-keeper", "moss-and-iron", "paper-harbor"]);
        },
    },
    {
        name: "several games in one run",
        isSlow: true,
        async play({ store, app, server }) {
            // Epic's checkout ends in different ways, and one game has no page of its own in the list.
            store.games = [
                epicGame("Lantern Keeper", { isWindowsOnly: true }),
                epicGame("Moss and Iron", { saysThanks: true, hasNoMapping: true }),
            ];
            store.freebies = [freebie("Paper Harbor"), freebie("Tin Orchard")];
            const { claimed } = await app.run();
            deepEqual(claimed, ["Lantern Keeper", "Moss and Iron", "Paper Harbor", "Tin Orchard"]);
            deepEqual(store.orders.toSorted(), ["lantern-keeper", "moss-and-iron", "paper-harbor", "tin-orchard"]);
            const first = server.requests.find(({ path }) => path === "/purchase/confirm");
            const second = server.pages.find(({ path }) => path === "/p/moss-and-iron");
            ok(second.from - first.at > 15_000, `the second game's page came ${second.from - first.at} ms after the first order`);
        },
    },
    {
        name: "already owned",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.freebies = [freebie("Paper Harbor")];
            store.library = new Set(["lantern-keeper", "paper-harbor"]);
            equal(sorted((await app.run()).summary), "already owned: Lantern Keeper, Paper Harbor");
            deepEqual(store.orders, []);
        },
    },
    {
        name: "signed out",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.freebies = [freebie("Paper Harbor")];
            store.signedIn.clear();
            equal(sorted((await app.run()).summary), "not signed in, so not claimed: Lantern Keeper, Paper Harbor");
            deepEqual(store.orders, []);
        },
    },
    {
        name: "a page that never answers",
        async play({ store, app }) {
            store.games = [epicGame("Silent Door", { isDead: true })];
            store.freebies = [freebie("Paper Harbor")];
            equal(sorted((await app.run()).summary), "claimed: Paper Harbor; not tried, its page did not load or answer: Silent Door");
            deepEqual(store.orders, ["paper-harbor"]);
        },
    },
    {
        name: "a page that never finishes loading",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { hangingImage: true })];
            equal((await app.run()).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "a slow store",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { slowness: 5 })];
            equal((await app.run()).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "killed before the order",
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            await app.run({ when: () => server.requests.some(({ path }) => path === "/purchase/preview"), then: app.kill });
            deepEqual(store.orders, []);
            equal((await app.run()).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "killed right after the order",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            await app.run({ when: () => store.orders.length === 1, then: app.kill });
            equal((await app.run()).summary, "already owned: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
];
