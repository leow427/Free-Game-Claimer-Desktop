// Signing in: whether the window says what to do, bears a wrong password and a captcha, and closes by itself once done.

import { deepEqual, equal, ok } from "node:assert/strict";
import { setTimeout as wait } from "node:timers/promises";
import { due, epicGame, freebie, HOUR } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";
import { until } from "../user.mjs";

/** Signs in as a person would. `fields`: the names the page gives them. */
async function signIn(user, window, { name, button }, password = ACCOUNT.password) {
    await user.type(window, name, ACCOUNT.email);
    await user.type(window, "Password", password);
    await user.click(window, button);
}

export const cases = [
    {
        name: "sign in to Epic, then claim",
        async play({ store, app }) {
            store.signedIn.clear();
            store.games = [epicGame("Lantern Keeper")];
            // It was Google the last time, and no run has noticed yet that this is over.
            const run = app.start(["signin", "epic"], { "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true });
            const window = await app.user.window('Sign in to Epic Games with your email and password, and tick "Remember me" if you see it: with Google, Epic signs you out after 8 hours');
            ok(window.title.startsWith("www.epicgames.com - "), window.title);
            const fields = { name: "Email Address", button: "Continue" };
            await signIn(app.user, window, fields, "a wrong one");
            await app.user.reads(window, "your email or password is wrong");
            equal(app.stored()["local:epicLoggedIn"], undefined);
            // Up to 20 s at Epic's page it could be Epic, still knowing the user. Lootnap counts from its first look at the page, 2 s after the start.
            await wait(25_000);
            await signIn(app.user, window, fields);
            await app.user.window("Signed in to Epic Games. This window closes by itself.");
            equal(await run.ended, 0);
            equal(app.stored()["local:epicLoggedIn"], true);
            equal(app.stored()["lootnap:epicSignedInWithGoogle"], false);
            equal((await app.run()).summary, "claimed: Lantern Keeper");
        },
    },
    {
        // The browser engine has to keep Epic's cookies, from one process of Lootnap's to the next, or the user is asked again.
        name: "sign in to Epic with a code, and be known after its session has ended",
        isSlow: true,
        async play({ store, app }) {
            const games = ["Lantern Keeper", "Copper Tides", "Paper Comet"].map((title) => epicGame(title));
            const SESSION_MS = 45_000;
            Object.assign(store, { games: [], wantsCode: true, sessionMs: SESSION_MS });
            const signing = app.start(["signin", "epic"]);
            const window = await app.user.window("Sign in to Epic Games");
            await signIn(app.user, window, { name: "Email Address", button: "Continue" });
            await app.user.reads(window, "Enter the code we sent you");
            await app.user.type(window, "Security code", "made-up-code");
            await app.user.click(window, "Continue");
            equal(await signing.ended, 0);
            for (const game of games) {
                await wait(SESSION_MS);
                store.games = [game];
                const later = { ...due(), "lootnap:lastEpicCheckout": Date.now() - 7 * HOUR };
                const { summary, events } = await app.run({ args: ["--scheduled"], storage: later });
                const renewed = events.filter(({ event }) => event === "renewal_ended").map(({ renewed }) => renewed);
                deepEqual([summary, renewed], [`claimed: ${game.title}`, [true]]);
            }
            equal(store.codesSent, 1);
        },
    },
    {
        name: "sign in with Google, at the second try",
        async play({ store, app }) {
            store.signedIn.clear();
            const run = app.start(["signin", "epic"]);
            const window = await app.user.window("Sign in to Epic Games");
            const popups = () => run.events().filter(({ event }) => event === "popup_closed").map(({ site, by }) => [site, by]);
            await app.user.click(window, "Sign in with Google");
            await app.user.close(await app.user.window("Google Accounts"));
            await until("the log's line on the popup", () => popups().length > 0);
            deepEqual(popups(), [["accounts.google.com", "user"]]);
            await app.user.click(window, "Sign in with Google");
            await app.user.click(await app.user.window("Google Accounts"), "Made-up account");
            equal(await run.ended, 0);
            equal(app.stored()["local:epicLoggedIn"], true);
            deepEqual(popups()[1], ["www.epicgames.com", "page"]);
            equal(app.stored()["lootnap:epicSignedInWithGoogle"], true);
        },
    },
    {
        name: "press Alt, then sign in",
        isElsewhere: process.platform !== "win32",
        // The key goes to the window in use.
        isAlone: true,
        async play({ store, app }) {
            store.signedIn.clear();
            const run = app.start(["signin", "epic"]);
            const window = await app.user.front("Sign in to Epic Games", 60_000);
            await app.user.reads(window, "Continue");
            await app.user.tapAlt(window);
            await signIn(app.user, window, { name: "Email Address", button: "Continue" });
            equal(await run.ended, 0);
            equal(app.stored()["local:epicLoggedIn"], true);
        },
    },
    {
        name: "sign in with a captcha",
        async play({ store, app }) {
            store.signedIn.clear();
            store.captchaAt.add("epic");
            const run = app.start(["signin", "epic"]);
            const window = await app.user.window("Sign in to Epic Games");
            await signIn(app.user, window, { name: "Email Address", button: "Continue" });
            await app.user.click(window, "I am human");
            equal(await run.ended, 0);
            equal(app.stored()["local:epicLoggedIn"], true);
        },
    },
    {
        name: "sign in to IndieGala, then claim",
        async play({ store, app }) {
            store.signedIn.clear();
            store.freebies = [freebie("Paper Harbor")];
            const run = app.start(["signin", "indiegala"], { "local:indieGalaCheck": false });
            const window = await app.user.window("Sign in to IndieGala with Google, or with your email and password");
            await signIn(app.user, window, { name: "Email", button: "Login" });
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:indieGalaLoggedIn"], app.stored()["local:indieGalaCheck"]], [true, true]);
            equal((await app.run()).summary, "claimed: Paper Harbor");
        },
    },
    {
        name: "a sign-in window closed too early",
        async play({ store, app }) {
            store.signedIn.clear();
            const run = app.start(["signin", "epic"]);
            const window = await app.user.window("Sign in to Epic Games");
            await app.user.reads(window, "Password");
            await app.user.close(window);
            equal(await run.ended, 0);
            ok(app.stored()["local:epicLoggedIn"] !== true);
        },
    },
    {
        name: "sign in again while Google's sign-in still holds",
        async play({ app }) {
            const run = app.start(["signin", "epic"], { "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true });
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:epicLoggedIn"], app.stored()["lootnap:epicSignedInWithGoogle"]], [true, true]);
        },
    },
    {
        name: "a sign-in window closed by someone who was signed in",
        async play({ store, app }) {
            // Epic's page stays on its form for some who are.
            store.signedIn.clear();
            const run = app.start(["signin", "epic"], { "local:epicLoggedIn": true });
            const window = await app.user.window("Sign in to Epic Games");
            await app.user.reads(window, "Password");
            await app.user.close(window);
            equal(await run.ended, 0);
            equal(app.stored()["local:epicLoggedIn"], true);
        },
    },
];
