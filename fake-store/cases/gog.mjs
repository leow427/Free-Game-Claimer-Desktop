// GOG: its one giveaway at a time, and the sign-in.

import { deepEqual, equal, ok } from "node:assert/strict";
import { ACCOUNT } from "../sign-in.mjs";

const GOG_ON = { "local:gogCheck": true };

const giveaway = (title) => ({ title, slug: title.toLowerCase().replaceAll(" ", "_") });

export const cases = [
    {
        name: "one GOG game",
        async play({ store, app }) {
            store.giveaway = giveaway("Velvet Comet");
            equal((await app.run({ storage: GOG_ON })).summary, "claimed: Velvet Comet");
            deepEqual(store.orders, ["velvet_comet"]);
        },
    },
    {
        name: "a GOG game already owned",
        async play({ store, app, server }) {
            store.giveaway = giveaway("Velvet Comet");
            store.library.add("velvet_comet");
            // GOG says so before any page is opened.
            equal((await app.run({ storage: GOG_ON })).summary, "nothing to claim");
            ok(!server.requests.some(({ path }) => path === "/giveaway/claim"), "tried to claim it again");
            deepEqual(store.orders, []);
        },
    },
    {
        name: "GOG signed out",
        async play({ store, app }) {
            store.giveaway = giveaway("Velvet Comet");
            store.signedIn.delete("gog");
            equal((await app.run({ storage: GOG_ON })).summary, "found 1 free game, claimed none; sign in to GOG");
            // From this the menu asks for the sign-in.
            equal(app.stored()["local:gogLoggedIn"], false);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "GOG has no giveaway",
        async play({ store, app }) {
            equal((await app.run({ storage: GOG_ON })).summary, "nothing to claim");
            equal(app.stored()["local:gogLoggedIn"], true);
            deepEqual(store.orders, []);
        },
    },
    // As on Dec 30 2026 at the real one: upstream asks for the list, gets a 503 and then reads it in a page of GOG's.
    {
        name: "GOG answers only in its own page, and has a game",
        async play({ store, app }) {
            [store.giveaway, store.isBusy] = [giveaway("Velvet Comet"), true];
            equal((await app.run({ storage: GOG_ON })).summary, "claimed: Velvet Comet");
            equal(app.stored()["local:gogHealth"].lastError.detail, "GOG's homepage answered 503");
        },
    },
    {
        name: "GOG answers only in its own page, and has no game",
        async play({ store, app }) {
            store.isBusy = true;
            equal((await app.run({ storage: GOG_ON })).summary, "nothing to claim");
            equal(app.stored()["local:gogHealth"].lastError.detail, "GOG's homepage answered 503");
        },
    },
    {
        name: "sign in to GOG, then claim",
        async play({ store, app }) {
            store.signedIn.clear();
            store.giveaway = giveaway("Velvet Comet");
            const run = app.start(["signin", "gog"], { "local:gogCheck": false });
            const window = await app.user.window("Choose Sign in on GOG's page, then use your email and password");
            ok(window.title.startsWith("www.gog.com - "), window.title);
            await app.user.click(window, "Sign in");
            const send = async (password) => {
                await app.user.type(window, "Email", ACCOUNT.email);
                await app.user.type(window, "Password", password);
                await app.user.click(window, "Log in now");
            };
            await send("a wrong one");
            await app.user.reads(window, "your email or password is wrong");
            ok(app.stored()["local:gogLoggedIn"] !== true);
            await send(ACCOUNT.password);
            await app.user.window("Signed in to GOG. This window closes by itself.");
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:gogLoggedIn"], app.stored()["local:gogCheck"]], [true, true]);
            equal((await app.run()).summary, "claimed: Velvet Comet");
            deepEqual(store.orders, ["velvet_comet"]);
        },
    },
];
