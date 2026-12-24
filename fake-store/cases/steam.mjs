// Steam: its list, its claims, the age check and the sign-in.

import { deepEqual, equal, ok } from "node:assert/strict";
import { HOUR, due, hash } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";

const STEAM_ON = { "local:steamCheck": true };

function steamGame(title, more = {}) {
    const [appId, subId] = [title, `of ${title}`].map((text) => parseInt(hash(text).slice(0, 6), 16) + 1);
    return { title, slug: title.toLowerCase().replaceAll(" ", "-"), appId, subId, price: 0, listedPrice: 0, ...more };
}

export const cases = [
    {
        name: "one Steam game",
        async play({ store, app }) {
            store.steamGames = [steamGame("Copper Tide")];
            equal((await app.run({ storage: STEAM_ON })).summary, "claimed: Copper Tide");
            deepEqual(store.orders, ["copper-tide"]);
        },
    },
    {
        name: "several Steam games",
        async play({ store, app, server }) {
            store.steamGames = [steamGame("Copper Tide"), steamGame("Night Orchard", { hasAgeCheck: true })];
            deepEqual((await app.run({ storage: STEAM_ON })).claimed, ["Copper Tide", "Night Orchard"]);
            deepEqual(store.orders.toSorted(), ["copper-tide", "night-orchard"]);
            ok(server.requests.some(({ path }) => path.startsWith("/agecheckset/")), "the age check was not answered");
        },
    },
    {
        name: "a Steam game already owned",
        async play({ store, app }) {
            store.steamGames = [steamGame("Copper Tide")];
            store.library.add("copper-tide");
            // Steam's own list of owned games says so, before any page is opened.
            equal((await app.run({ storage: STEAM_ON })).summary, "nothing to claim");
            deepEqual(store.orders, []);
        },
    },
    {
        name: "Steam signed out",
        async play({ store, app }) {
            store.steamGames = [steamGame("Copper Tide")];
            store.signedIn.delete("steam");
            equal((await app.run({ storage: STEAM_ON })).summary, "not signed in, so not claimed: Copper Tide");
            deepEqual(store.orders, []);
        },
    },
    {
        name: "a Steam game that costs money is left alone",
        async play({ store, app, server }) {
            const listed = steamGame("Costly Crown", { price: 599, listedPrice: 599 });
            // Its giveaway ended after the search was made.
            store.steamGames = [listed, steamGame("Late Lantern", { price: 599 })];
            equal((await app.run({ storage: STEAM_ON })).summary, "Steam shows no free offer: Late Lantern");
            ok(!server.requests.some(({ path }) => path.startsWith(`/app/${listed.appId}/`)), "opened the page of a game listed with a price");
            deepEqual(store.orders, []);
        },
    },
    {
        name: "sign in to Steam, then claim",
        async play({ store, app }) {
            store.signedIn.clear();
            store.steamGames = [steamGame("Copper Tide")];
            const run = app.start(["signin", "steam"], { "local:steamCheck": false });
            const window = await app.user.window('Sign in to Steam with your account name and password, and tick "Remember me"');
            ok(window.title.startsWith("store.steampowered.com - "), window.title);
            const signIn = async (password) => {
                await app.user.type(window, "Sign in with account name", ACCOUNT.email);
                await app.user.type(window, "Password", password);
                await app.user.click(window, "Sign in");
            };
            await signIn("a wrong one");
            await app.user.reads(window, "your email or password is wrong");
            ok(app.stored()["local:steamLoggedIn"] !== true);
            await signIn(ACCOUNT.password);
            await app.user.window("Signed in to Steam. This window closes by itself.");
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:steamLoggedIn"], app.stored()["local:steamCheck"]], [true, true]);
            equal((await app.run()).summary, "claimed: Copper Tide");
            deepEqual(store.orders, ["copper-tide"]);
        },
    },
    {
        name: "a Steam claim that fails, then works",
        async play({ store, app }) {
            store.steamGames = [steamGame("Copper Tide", { failures: 1 })];
            equal((await app.run({ storage: STEAM_ON })).summary, "the store did not answer: Copper Tide");
            deepEqual(store.orders, []);
            // Upstream tries a game once a day.
            const attempts = Object.entries(app.stored()["local:steamClaimAttempts"])
                .map(([link, at]) => [link, new Date(Date.parse(at) - 25 * HOUR).toISOString()]);
            const later = { ...due(), "local:steamClaimAttempts": Object.fromEntries(attempts) };
            equal((await app.run({ args: ["--scheduled"], storage: later })).summary, "claimed: Copper Tide");
            deepEqual(store.orders, ["copper-tide"]);
        },
    },
];
