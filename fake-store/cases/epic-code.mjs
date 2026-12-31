// Epic wants a code of its own after Google: Lootnap sets off one at most, never types it, and says what to do instead.

import { deepEqual, equal, ok } from "node:assert/strict";
import { setTimeout as wait } from "node:timers/promises";
import { due, epicGame, rested } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";
import { until } from "../user.mjs";

const RUN_MS = 3 * 60_000;
// No notification of Lootnap's own there: cases/page.mjs.
const isElsewhere = Boolean(process.env.LOOTNAP_CONTAINER);

// In words, since its digits could be in a time or an id.
const CODE = "made-up-code";
const WITHOUT_GOOGLE = 'Sign in to Epic Games with your email and password, and tick "Remember me" if you see it: with Google, Epic may want a code each time';
const known = (app) => app.stored()["lootnap:epicSignedInWithGoogle"];
const pressed = (events) => events.filter(({ event }) => event === "google_pressed").length;
/** How each renewal ended: whether it worked, and why not. */
const ended = (events) => events.filter(({ event }) => event === "renewal_ended").map(({ renewed, reason }) => [renewed, reason]);
/** Signed out, and known to want a code with Google. */
const wantsCode = () => ({ "local:epicLoggedIn": false, "lootnap:epicSignedInWithGoogle": "code" });

/** A check with a game to claim, while Epic has ended the sign-in: the button is left alone, and no other code comes. */
async function staysAway(store, app, note = "code", codesSent = 1) {
    const { summary, events } = await app.run({ args: ["--scheduled"], storage: due() });
    equal(summary, "not signed in, so not claimed: Lantern Keeper");
    deepEqual([pressed(events), store.codesSent, known(app)], [0, codesSent, note]);
}

/** The user takes Google and types the code. Nobody has it within 10 s, and Lootnap looks at the page each second. */
async function signsInWithCode(app, run, window) {
    await app.user.click(window, "Sign in with Google");
    await app.user.reads(window, "Enter the code we sent you");
    await until("the log's line on the popup", () => run.events().some(({ event }) => event === "popup_closed"));
    await wait(13_000);
    await app.user.type(window, "Security code", CODE);
    await app.user.click(window, "Continue");
    equal(await run.ended, 0);
}

export const cases = [
    {
        name: "Epic wants a code: a check sets off one, and the next none",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, wantsCode: true });
            const storage = { ...due(), "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true };
            const { summary, events } = await app.run({ args: ["--scheduled"], storage });
            equal(summary, "not signed in, so not claimed: Lantern Keeper");
            deepEqual([pressed(events), ended(events)], [1, [[false, "code_wanted"]]]);
            deepEqual([known(app), app.stored()["local:epicLoggedIn"], app.stored()["local:epicSignOuts"]?.length, store.codesSent], ["code", false, 1, 1]);
            await staysAway(store, app);
            equal(app.stored()["local:epicSignOuts"]?.length, 1);
            deepEqual(store.orders, []);
            if (isElsewhere) return;
            app.start([], rested());
            const { title, body } = await app.user.notice("Sign in to Epic Games", RUN_MS);
            equal(title, "Sign in to Epic Games");
            ok(body.endsWith(' With Google, Epic may want a code each time. Use your email and password, tick "Remember me" if you see it, and you stay signed in for longer.'), body);
            equal(store.codesSent, 1);
        },
    },
    {
        name: "Epic wants a code: not when its store is only slow, so the next check tries again",
        isSlow: true,
        async play({ store, app }) {
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, googleAsksMs: 5000 });
            const storage = { ...due(), "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true };
            // Before Google's popup opens. The page for the sign-in has no such header.
            const slowDown = () => { store.headerMs = 90_000; };
            const { events } = await app.run({ args: ["--scheduled"], storage, when: ({ events }) => pressed(events), then: slowDown });
            deepEqual([ended(events), known(app), app.stored()["lootnap:epicRenewalsFailed"]], [[[false, "store_silent"]], true, 1]);
            Object.assign(store, { headerMs: 0, googleAsksMs: 0 });
            store.signedIn.delete("epic");
            const next = await app.run({ args: ["--scheduled"], storage: due() });
            deepEqual([ended(next.events).at(-1), app.stored()["local:epicLoggedIn"]], [[true, undefined], true]);
        },
    },
    {
        name: "Epic wants a code: the user types it, and the next check sets off none",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, wantsCode: true });
            const run = app.start(["signin", "epic"], { "local:epicLoggedIn": false });
            await signsInWithCode(app, run, await app.user.window("Sign in to Epic Games"));
            deepEqual([app.stored()["local:epicLoggedIn"], known(app)], [true, "code"]);
            ok(!(app.output + JSON.stringify(app.stored())).includes(CODE), "the code is nobody's business");
            // Epic ends such a sign-in after 8 hours.
            store.signedIn.delete("epic");
            await staysAway(store, app);
        },
    },
    {
        name: "Epic wants a code: at a page that Lootnap does not know, a check sets off one, and none after the user typed the next",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            Object.assign(store, { isKnownToGoogle: true, wantsCode: true, isCodePageUnknown: true });
            const storage = { ...due(), "local:epicLoggedIn": true, "lootnap:epicSignedInWithGoogle": true };
            const { events } = await app.run({ args: ["--scheduled"], storage });
            deepEqual([pressed(events), ended(events), known(app), store.codesSent], [1, [[false, "popup_closed"]], "stuck", 1]);
            const run = app.start(["signin", "epic"]);
            await signsInWithCode(app, run, await app.user.window(WITHOUT_GOOGLE));
            deepEqual([app.stored()["local:epicLoggedIn"], known(app), store.codesSent], [true, "stuck", 2]);
            // Epic ends such a sign-in after 8 hours.
            store.signedIn.delete("epic");
            await staysAway(store, app, "stuck", 2);
        },
    },
    {
        name: "Epic wants a code: it was turned off, so Google is the way in again",
        async play({ store, app }) {
            store.signedIn.delete("epic");
            store.isKnownToGoogle = true;
            const run = app.start(["signin", "epic"], wantsCode());
            await app.user.click(await app.user.window(WITHOUT_GOOGLE), "Sign in with Google");
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:epicLoggedIn"], known(app)], [true, true]);
        },
    },
    {
        name: "Epic wants a code: the user signs in with the password instead",
        isSlow: true,
        async play({ store, app }) {
            store.signedIn.delete("epic");
            const run = app.start(["signin", "epic"], wantsCode());
            const window = await app.user.window(WITHOUT_GOOGLE);
            await app.user.reads(window, "Password");
            // Up to 20 s at Epic's page it could be Epic, still knowing the user. Lootnap counts from its first look at the page, 2 s after the start.
            await wait(25_000);
            await app.user.type(window, "Email Address", ACCOUNT.email);
            await app.user.type(window, "Password", ACCOUNT.password);
            await app.user.click(window, "Continue");
            equal(await run.ended, 0);
            deepEqual([app.stored()["local:epicLoggedIn"], known(app)], [true, false]);
        },
    },
];
