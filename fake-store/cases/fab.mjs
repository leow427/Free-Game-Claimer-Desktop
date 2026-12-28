// Fab: assets it adds by itself, and those on sale for nothing, which go through Epic's checkout.

import { deepEqual, equal, ok } from "node:assert/strict";
import { HOUR, due, epicGame, fabAsset } from "../made-up.mjs";

const ON = { "local:fabCheck": true };
const NOT_FREE = "the checkout showed a price, so nothing was ordered";

export const cases = [
    {
        name: "Fab's free assets",
        isSlow: true,
        async play({ store, app }) {
            // The account is new to Fab, whose licence agreement upstream then accepts for it.
            store.hasFabTerms = false;
            store.fabAssets = [fabAsset("Mossy Rocks", { isFree: true }), fabAsset("Old Bridge")];
            const { claimed, events } = await app.run({ storage: ON });
            deepEqual(claimed, ["Mossy Rocks", "Old Bridge"]);
            deepEqual([store.fabAdded, store.orders], [["mossy-rocks"], ["old-bridge"]]);
            const ended = events.filter(({ event }) => event === "attempt_ended");
            deepEqual(ended.map((line) => [line.store, line.outcome]), [["Fab", "claimed"], ["Fab", "claimed"]]);
            ok(!app.output.includes("Made-up Seller"), "the seller's name is in the log");
            equal((await app.run({ storage: ON })).summary, "nothing to claim");
        },
    },
    {
        name: "a Fab asset that costs something",
        isSlow: true,
        async play({ store, app }) {
            store.fabAssets = [fabAsset("Costly Castle", { price: 1999 })];
            equal((await app.run({ storage: ON })).summary, `${NOT_FREE}: Costly Castle`);
            deepEqual([store.orders, store.clicks, store.fabAdded], [[], [], []]);
        },
    },
    {
        name: "signed out of Fab",
        async play({ store, app }) {
            store.fabAssets = [fabAsset("Old Bridge")];
            store.signedIn.delete("fab");
            equal((await app.run({ storage: ON })).summary, "not signed in, so not claimed: Old Bridge");
            equal(app.stored()["local:fabLoggedIn"], false);
            deepEqual([store.orders, store.fabAdded], [[], []]);
        },
    },
    {
        name: "Fab while its switch is off",
        async play({ store, app, server }) {
            store.fabAssets = [fabAsset("Old Bridge")];
            store.games = [epicGame("Lantern Keeper")];
            equal((await app.run()).summary, "claimed: Lantern Keeper");
            equal(server.requests.filter(({ host }) => host === "www.fab.com").length, 0);
        },
    },
    {
        name: "a dry run with Fab on",
        isSlow: true,
        async play({ store, app, server }) {
            store.hasFabTerms = false;
            store.fabAssets = [fabAsset("Mossy Rocks", { isFree: true }), fabAsset("Old Bridge")];
            store.games = [epicGame("Lantern Keeper")];
            await app.start(["claim", "--dry-run"], ON).ended;
            deepEqual([store.orders, store.fabAdded, store.hasFabTerms], [[], [], false]);
            equal(server.pages.filter(({ host }) => host === "www.fab.com").length, 0);
        },
    },
    {
        name: "scheduled runs with two checkouts of Fab's",
        isSlow: true,
        async play({ store, app }) {
            // The one after the asset that waits needs no checkout.
            store.fabAssets = [fabAsset("Old Bridge"), fabAsset("Stone Well"), fabAsset("Mossy Rocks", { isFree: true })];
            const first = await app.run({ args: ["--scheduled"], storage: { ...due(), ...ON } });
            deepEqual(first.claimed, ["Mossy Rocks", "Old Bridge"]);
            ok(first.summary.includes("saved for a later check: Stone Well"), first.summary);
            ok(app.stored()["lootnap:badge"] !== "!", "nothing for the user to look at");
            const later = { ...due(), "lootnap:lastEpicCheckout": Date.now() - 7 * HOUR };
            deepEqual((await app.run({ args: ["--scheduled"], storage: later })).claimed, ["Stone Well"]);
        },
    },
    {
        name: "sign in to Fab",
        async play({ store, app }) {
            // Epic knows the user, so its page only sends them back.
            store.signedIn.delete("fab");
            const run = app.start(["signin", "fab"]);
            equal(await run.ended, 0);
            const { "local:fabLoggedIn": isSignedIn, "local:fabCheck": isOn } = app.stored();
            deepEqual([isSignedIn, isOn], [true, true]);
        },
    },
];
