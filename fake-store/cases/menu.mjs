// The app as it stays by the clock: its menu, its main window, and what it tells the user by itself.

import { deepEqual, equal, ok } from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOUR, due, epicGame } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";
import { until } from "../user.mjs";

const MAIN = "Free Game Claimer Desktop";
const RUN_MS = 3 * 60_000;

/** The app as the user starts it, with its main window. */
async function open(app, storage) {
    const run = app.start([], storage);
    return { run, main: await app.user.window(MAIN, 60_000) };
}

/** Once a line or an item of the menu has that text. */
const menuSays = (user, text, ms = RUN_MS) =>
    until(`"${text}" in the menu`, async () => (await user.menu()).find(({ label }) => label.includes(text)), ms, 1000);

/** FGCD says by itself, within `ms`, that the game needs the user, who then claims it from the menu. */
async function solveFromMenu(store, app, ms, storage) {
    const { user } = app;
    const { main } = await open(app, storage);
    await user.close(main);
    const notice = await user.notice("Lantern Keeper needs you", ms);
    ok(notice.body.startsWith('Choose "Claim Lantern Keeper" in FGCD\'s menu: '), notice.body);
    ok(!(await user.windows()).some(({ isOnTop }) => isOnTop), "the store's window came up by itself");
    await menuSays(user, "Needs you: Lantern Keeper");
    await user.choose("Claim Lantern Keeper");
    await user.notice("Its window is in front.", 60_000);
    const window = await until("the captcha's window in front", async () => (await user.windows()).find(({ isOnTop }) => isOnTop));
    app.show("a captcha from the menu");
    await user.click(window, "I am human");
    await user.notice("Check finished: claimed: Lantern Keeper.", RUN_MS);
    await until("a menu that needs nothing", async () => !(await user.menu()).some(({ label }) => label.includes("Needs you")), 30_000, 1000);
    deepEqual(store.orders, ["lantern-keeper"]);
}

export const cases = [
    {
        name: "claim from the menu",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { run, main } = await open(app);
            await app.user.close(main);
            await app.user.gone(MAIN);
            const { title } = await app.user.notice("FGCD keeps running");
            equal(title, "FGCD keeps running");
            await app.user.choose("Claim now");
            ok(!(await menuSays(app.user, "Claim now")).isEnabled, "a second run can be started during the first");
            equal((await app.user.notice("Check finished", RUN_MS)).body, "Check finished: claimed: Lantern Keeper.");
            await menuSays(app.user, "Last run, less than an hour ago: claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
            await app.user.choose("Quit");
            equal(await run.ended, 0);
        },
    },
    {
        name: "claim from the main window",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { main } = await open(app);
            await app.user.click(main, "Claim now");
            await app.user.reads(main, "Check finished: claimed: Lantern Keeper.", RUN_MS);
            await app.user.click(main, "Claimed");
            await app.user.reads(main, "Lantern Keeper");
            app.show("the main window");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "sign in from the menu, then claim",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            const { main } = await open(app, { "local:epicLoggedIn": false });
            await app.user.reads(main, "Epic Games: you're not signed in, so FGCD can't claim its free games.");
            await menuSays(app.user, "Signed out, choose Sign in: Epic Games");
            await app.user.choose("Sign in", "Epic Games (signed out)");
            const window = await app.user.window("Sign in to Epic Games");
            await app.user.reads(window, "Password");
            app.show("a sign-in");
            await app.user.type(window, "Email Address", ACCOUNT.email);
            await app.user.type(window, "Password", ACCOUNT.password);
            await app.user.click(window, "Continue");
            await app.user.gone("Sign in to Epic Games", 60_000);
            await until("the main window without the notice", async () => !(await app.user.read(main)).includes("you're not signed in"));
            await app.user.choose("Claim now");
            await app.user.reads(main, "Check finished: claimed: Lantern Keeper.", RUN_MS);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "a captcha that waits for the user",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { captchaMs: 24 * HOUR, endsInDays: 1 })];
            // As a scheduled run leaves it.
            const waiting = { title: "Lantern Keeper", quiet_attempts: 1, last_attempt_at: Date.now() - HOUR, ends_at: Date.now() + 24 * HOUR };
            writeFileSync(join(app.dir, "pending.json"), JSON.stringify({ games: { "p/lantern-keeper": waiting }, missed: {} }));
            await solveFromMenu(store, app, 60_000);
        },
    },
    {
        name: "a captcha in a scheduled run",
        // Upstream waits ten minutes for a hidden captcha to go away.
        isLong: true,
        async play({ store, app }) {
            // It ends too soon to wait for more quiet tries.
            store.games = [epicGame("Lantern Keeper", { captchaMs: 24 * HOUR, endsInDays: 1 })];
            await solveFromMenu(store, app, 15 * 60_000, due());
        },
    },
    {
        name: "signed out in a scheduled run",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            const { main } = await open(app, due());
            await app.user.close(main);
            const notice = await app.user.notice("Sign in to Epic Games", RUN_MS);
            ok(notice.body.startsWith('Choose "Sign in" in FGCD\'s menu: '), notice.body);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "quit during a claim run",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { run } = await open(app);
            await app.user.choose("Claim now");
            await menuSays(app.user, "Quit (this run still finishes)");
            await app.user.choose("Quit (this run still finishes)");
            equal(await run.ended, 0);
            await until("the order", () => store.orders.length > 0, RUN_MS);
            await until("the end of the run", () => app.user.processes.size === 0, RUN_MS);
            ok(app.stored()["fgcd:lastRun"].summary.includes("claimed: Lantern Keeper"));
        },
    },
    {
        name: "starting the app again opens its window",
        async play({ app }) {
            const { main } = await open(app);
            await app.user.close(main);
            await app.user.gone(MAIN);
            equal(await app.start([]).ended, 0);
            await app.user.window(MAIN);
            equal((await app.user.windows()).filter(({ title }) => title === MAIN).length, 1);
        },
    },
];
