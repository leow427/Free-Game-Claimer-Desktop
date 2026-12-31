// The app as it stays by the clock: its menu, its main window, and what it tells the user by itself.

import { deepEqual, equal, ok } from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOUR, due, epicGame, fabAsset, rested } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";
import { until } from "../user.mjs";

const MAIN = "Lootnap";
const RUN_MS = 3 * 60_000;
// Neither a menu nor a window of Lootnap's own there: cases/page.mjs.
const isElsewhere = Boolean(process.env.LOOTNAP_CONTAINER);

/** The app as the user starts it, with its main window. */
async function open(app, storage = rested()) {
    const run = app.start([], storage);
    return { run, main: await app.user.window(MAIN, 60_000) };
}

/** Once a line or an item of the menu has that text. */
const menuSays = (user, text, ms = RUN_MS) =>
    until(`"${text}" in the menu`, async () => (await user.menu()).find(({ label }) => label.includes(text)), ms, 1000);

/** Lootnap says by itself, within `ms`, that this one game needs the user, who then claims it from the menu. */
async function solveFromMenu(store, app, title, ms) {
    // It ends too soon to wait for more quiet tries.
    store.games = [epicGame(title, { captchaMs: 24 * HOUR, endsInDays: 1 })];
    const { user } = app;
    const { main } = await open(app, due());
    await user.close(main);
    const notice = await user.notice(`${title} needs you`, ms);
    ok(notice.body.startsWith(`Choose "Claim ${title}" in Lootnap's menu: `), notice.body);
    ok(!(await user.windows()).some(({ isOnTop }) => isOnTop), "the store's window came up by itself");
    await menuSays(user, `Needs you: ${title}`);
    // Grey until that run is over.
    await until(`"Claim ${title}" to choose`, async () => (await user.menu()).some(({ label, isEnabled }) => label === `Claim ${title}` && isEnabled), RUN_MS, 1000);
    await user.choose(`Claim ${title}`);
    await user.notice(`${title}: the store shows a captcha. Its window is in front.`, 60_000);
    const window = await until("the captcha's window in front", async () => (await user.windows()).find(({ isOnTop }) => isOnTop));
    await user.click(window, "I am human");
    await user.notice(`Check finished: claimed: ${title}.`, RUN_MS);
    await until("a menu that needs nothing", async () => !(await user.menu()).some(({ label }) => label.includes("Needs you")), 30_000, 1000);
    deepEqual(store.orders, [store.games[0].slug]);
}

export const cases = [
    {
        name: "claim from the menu",
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Juniper Road")];
            const { run, main } = await open(app);
            await app.user.close(main);
            await app.user.gone(MAIN);
            const { title } = await app.user.notice("Lootnap keeps running");
            equal(title, "Lootnap keeps running");
            await app.user.choose("Claim now");
            // No second run during the first.
            await until("a grey Claim now", async () => (await app.user.menu()).some(({ label, isEnabled }) => label === "Claim now" && !isEnabled), 10_000);
            await app.user.notice("Check finished: claimed: Juniper Road.", RUN_MS);
            await menuSays(app.user, "Last check, less than an hour ago: claimed: Juniper Road");
            deepEqual(store.orders, ["juniper-road"]);
            await app.user.choose("Quit");
            equal(await run.ended, 0);
        },
    },
    {
        name: "claim from the main window",
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { main } = await open(app);
            await app.user.click(main, "Claim now");
            await app.user.reads(main, "Check finished: claimed: Lantern Keeper.", RUN_MS);
            await app.user.click(main, "Claimed");
            await app.user.reads(main, "Lantern Keeper");
            await app.show("the main window");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "the main window, put away, comes back from the menu",
        // Another copy's window would be in front of its own on the same screen.
        isAlone: true,
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { user } = app;
            const { main } = await open(app);
            // More than once: on Linux it was a matter of milliseconds whether it came back (`raise` in src/store_window.rs).
            for (let times = 0; times < 5; times++) {
                await user.leave(main);
                await user.gone(MAIN);
                await user.choose("Open Lootnap");
                await user.front(MAIN);
            }
            await user.click(main, "Claim now");
            await user.reads(main, "Check finished: claimed: Lantern Keeper.", RUN_MS);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "press Alt in the main window, then go on",
        isElsewhere: isElsewhere || process.platform !== "win32",
        // The key goes to the window in use.
        isAlone: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { user } = app;
            const { main } = await open(app);
            await user.front(MAIN);
            await user.tapAlt(main);
            await user.click(main, "Claim now");
            await user.reads(main, "Check finished: claimed: Lantern Keeper.", RUN_MS);
        },
    },
    {
        name: "sign in from the menu, then claim",
        // Another copy's window would be in front of its own on the same screen.
        isAlone: true,
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            const { main } = await open(app, { ...rested(), "local:epicLoggedIn": false });
            await app.user.reads(main, "Epic Games: you're not signed in, so Lootnap can't claim its free games.");
            await menuSays(app.user, "Signed out, choose Sign in: Epic Games");
            await app.user.choose("Sign in", "Epic Games (signed out)");
            // The main window is still open.
            const window = await app.user.front("Sign in to Epic Games");
            await app.user.reads(window, "Password");
            await app.show("a sign-in");
            await app.user.type(window, "Email Address", ACCOUNT.email);
            await app.user.type(window, "Password", ACCOUNT.password);
            await app.user.click(window, "Continue");
            await app.user.gone("Sign in to Epic Games", 60_000);
            await until("the main window without the notice", async () => !(await app.user.read(main)).includes("you're not signed in"));
            // Grey as long as the sign-in window is there, which says for a moment that it closes by itself.
            await until("Claim now", async () => (await app.user.menu()).some(({ label, isEnabled }) => label === "Claim now" && isEnabled));
            await app.user.choose("Claim now");
            await app.user.reads(main, "Check finished: claimed: Lantern Keeper.", RUN_MS);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "a captcha that waits for the user",
        isElsewhere,
        async play({ store, app }) {
            // As a scheduled run leaves it.
            const waiting = { title: "Hollow Tower", quiet_attempts: 1, last_attempt_at: Date.now() - HOUR, ends_at: Date.now() + 24 * HOUR };
            writeFileSync(join(app.dir, "pending.json"), JSON.stringify({ games: { "p/hollow-tower": waiting }, missed: {} }));
            await solveFromMenu(store, app, "Hollow Tower", 60_000);
        },
    },
    {
        name: "a captcha in a scheduled run",
        isElsewhere,
        // Upstream waits ten minutes for a hidden captcha to go away.
        isLong: true,
        play: ({ store, app }) => solveFromMenu(store, app, "Winter Signal", 15 * 60_000),
    },
    {
        name: "a captcha in a scheduled run, solved from the window",
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Winter Signal", { captchaMs: 24 * HOUR })];
            const { user } = app;
            const { run, main } = await open(app, due());
            await user.click(main, "Needs captcha", RUN_MS);
            ok(!(await user.windows()).some(({ isOnTop }) => isOnTop), "the store's window came up by itself");
            await app.show("a captcha that a scheduled run met");
            await user.click(main, "Try again");
            const window = await until("the captcha's window in front", async () => (await user.windows()).find(({ isOnTop }) => isOnTop));
            await user.click(window, "I am human");
            await user.reads(main, "Check finished: claimed: Winter Signal.", RUN_MS);
            deepEqual(store.orders, ["winter-signal"]);
            equal(run.events().filter(({ event }) => event === "checkout_started").length, 1, "it is the page that waited, not another try");
        },
    },
    {
        name: "a captcha in Fab's checkout in a scheduled run, solved from the window",
        isElsewhere,
        async play({ store, app }) {
            store.fabAssets = [fabAsset("Old Bridge", { captchaMs: 24 * HOUR })];
            const { user } = app;
            const { run, main } = await open(app, { ...due(), "local:fabCheck": true });
            await user.click(main, "Needs captcha", RUN_MS);
            ok(!(await user.windows()).some(({ isOnTop }) => isOnTop), "the store's window came up by itself");
            await app.show("a captcha of Fab's that a scheduled run met");
            await user.click(main, "Try again");
            const window = await until("the captcha's window in front", async () => (await user.windows()).find(({ isOnTop }) => isOnTop));
            await user.click(window, "I am human");
            await user.reads(main, "Check finished: claimed: Old Bridge.", RUN_MS);
            deepEqual(store.orders, ["old-bridge"]);
            equal(run.events().filter(({ event }) => event === "checkout_started").length, 1, "it is the page that waited, not another try");
        },
    },
    {
        name: "a captcha in a scheduled run, solved from the menu during it",
        isElsewhere,
        async play({ store, app }) {
            // It waits from an earlier run, long enough ago for one more quiet try.
            const waiting = { title: "Hollow Tower", quiet_attempts: 1, last_attempt_at: Date.now() - 25 * HOUR, ends_at: Date.now() + 5 * 24 * HOUR };
            writeFileSync(join(app.dir, "pending.json"), JSON.stringify({ games: { "p/hollow-tower": waiting }, missed: {} }));
            store.games = [epicGame("Hollow Tower", { captchaMs: 24 * HOUR })];
            const { user } = app;
            const { run, main } = await open(app, due());
            await user.reads(main, "Needs captcha", RUN_MS);
            await until("the item to choose", async () => (await user.menu()).some(({ label, isEnabled }) => label === "Claim Hollow Tower" && isEnabled), 10_000, 1000);
            await user.choose("Claim Hollow Tower");
            const window = await until("the captcha's window in front", async () => (await user.windows()).find(({ isOnTop }) => isOnTop));
            await user.click(window, "I am human");
            await user.reads(main, "Check finished: claimed: Hollow Tower.", RUN_MS);
            deepEqual(store.orders, ["hollow-tower"]);
            equal(run.events().filter(({ event }) => event === "checkout_started").length, 1, "it is the page that waited, not another try");
        },
    },
    {
        name: "signed out in a scheduled run",
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.delete("epic");
            const { main } = await open(app, due());
            await app.user.close(main);
            const notice = await app.user.notice("Sign in to Epic Games", RUN_MS);
            ok(notice.body.startsWith('Choose "Sign in" in Lootnap\'s menu: '), notice.body);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "report a bug from the menu",
        isElsewhere,
        async play({ store, app }) {
            const { user } = app;
            const { main } = await open(app);
            await user.close(main);
            await user.gone(MAIN);
            // The window only starts then.
            await user.choose("Report a bug…");
            const window = await user.window(MAIN, 60_000);
            await user.reads(window, "It's anonymous unless you add your email.");
            await user.type(window, "What happened?", "The lantern went out.");
            await app.show("a bug report");
            store.isInboxFull = true;
            await user.click(window, "Send report");
            await user.reads(window, "Couldn't send the report.");
            await user.click(window, "Report on GitHub instead");
            await until("the issue in the browser", () => user.opened.some((address) => address.includes("/issues/new?") && address.includes("The+lantern+went+out.")));
            deepEqual(store.reports, []);
            store.isInboxFull = false;
            await user.click(window, "Send report");
            await user.reads(window, "Sent. Thank you for the report.");
            equal(store.reports.length, 1);
            const [{ message, ...others }] = store.reports;
            deepEqual(others, { _subject: "Lootnap bug report" }, "it is anonymous");
            for (const part of ["The lantern went out.", "Diagnostics\nExtension: ", "Lootnap's log: not included"]) ok(message.includes(part), message);
            // The button in the header, with an empty form.
            await user.click(window, "Close");
            await user.click(window, "Report a bug");
            await user.type(window, "Your email, if you'd like a reply (optional)", "someone@example.com");
            await user.reads(window, "your words, your email address, Lootnap's version");
            ok(!(await user.read(window)).includes("Thank you for the report."));
        },
    },
    {
        name: "quit during a claim run",
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            const { run } = await open(app);
            await app.user.choose("Claim now");
            await menuSays(app.user, "Quit (this run still finishes)");
            await app.user.choose("Quit (this run still finishes)");
            equal(await run.ended, 0);
            await until("the order", () => store.orders.length > 0, RUN_MS);
            await until("the end of the run", () => app.user.processes.size === 0, RUN_MS);
            ok(app.stored()["lootnap:lastRun"].summary.includes("claimed: Lantern Keeper"));
        },
    },
    {
        name: "starting the app again opens its window",
        // macOS itself tells the running one, and only of an app it knows, not of a test copy.
        isElsewhere: isElsewhere || process.platform === "darwin",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            // Never checked before, so it does that first, by itself.
            const { main } = await open(app, {});
            let window = main;
            // More than once: the closed window's process ends a moment later, and only a start in between was lost.
            for (let times = 0; times < 3; times++) {
                await app.user.close(window);
                await app.user.gone(MAIN);
                // EXIT_BUSY in src/main.rs: the one that runs opens its window.
                equal(await app.start([]).ended, 3);
                window = await app.user.window(MAIN);
                equal((await app.user.windows()).filter(({ title }) => title === MAIN).length, 1);
            }
            await until("the order", () => store.orders.length > 0, RUN_MS);
        },
    },
];
