// Epic Games: one claim after another, and what can come between.

import { deepEqual, equal, ok } from "node:assert/strict";
import { HOUR, due, epicGame, rested } from "../made-up.mjs";

const MINUTE = 60_000;
const DAY = 24 * HOUR;

/** What upstream and the tray stored when `title` was announced, `hoursAgo` before now being the hour it became free. */
function announced(title, hoursAgo, schedule) {
    const { slug } = epicGame(title);
    const startDate = new Date(Date.now() - hoursAgo * HOUR).toISOString();
    const unlock = { name: "epicUnlock", scheduledTime: Date.now() - hoursAgo * HOUR + 2 * MINUTE };
    return {
        ...schedule,
        "local:futureGames": [{ title, platform: "Epic Games", link: `https://store.epicgames.com/p/${slug}`, img: "", startDate, future: true }],
        "lootnap:alarms": [...schedule["lootnap:alarms"], unlock],
    };
}
async function signInWithGoogle(app) {
    const run = app.start(["signin", "epic"]);
    await app.user.click(await app.user.window("Sign in to Epic Games"), "Sign in with Google");
    equal(await run.ended, 0);
    equal(app.stored()["local:epicLoggedIn"], true);
}

const alarmOf = (app, name) => app.stored()["lootnap:alarms"].find((alarm) => alarm.name === name);

export const cases = [
    {
        name: "the store gone between two games",
        isSlow: true,
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper"), epicGame("Moss and Iron")];
            const { summary } = await app.run({ when: ({ claimed }) => claimed === 1, then: server.leave });
            // Upstream asks the other stores while it claims at Epic, so they had answered.
            equal(summary, "claimed: Lantern Keeper; not tried, its page did not load or answer: Moss and Iron");
            server.comeBack();
            deepEqual((await app.run()).claimed, ["Moss and Iron"]);
            deepEqual(store.orders, ["lantern-keeper", "moss-and-iron"]);
        },
    },
    {
        name: "no store to be reached",
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            server.leave();
            equal((await app.run()).summary, "could not reach Epic Games, IndieGala");
            server.comeBack();
            deepEqual((await app.run()).claimed, ["Lantern Keeper"]);
        },
    },
    {
        name: "the store gone during a checkout",
        isSlow: true,
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            const isAtCheckout = () => server.requests.some(({ path }) => path === "/purchase/preview");
            const { claimed } = await app.run({ when: isAtCheckout, then: server.leave });
            deepEqual([claimed, store.orders], [[], []]);
            server.comeBack();
            equal((await app.run()).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "a paid order is refused",
        isSlow: true,
        async play({ store, app }) {
            store.games = [epicGame("Costly Crown", { price: 1999 })];
            equal((await app.run()).summary, "the checkout showed a price, so nothing was ordered: Costly Crown");
            deepEqual([store.orders, store.clicks], [[], []]);
        },
    },
    {
        name: "one Epic game",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            equal((await app.run()).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "an announced game that is free now",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper"), epicGame("Moss and Iron", { startsInDays: 6 })];
            // An hour after the last check, so nothing but the unlock starts one.
            const storage = announced("Lantern Keeper", 0.05, rested());
            equal((await app.run({ args: ["--scheduled"], storage })).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
            ok(alarmOf(app, "checkFreeGames").scheduledTime - Date.now() > 5.9 * HOUR, "the ordinary check waits anew");
            // Upstream looks once more after 15 minutes, in case Epic's list lags, and then waits for the next game.
            const again = app.stored()["lootnap:alarms"].map((alarm) => (alarm.name === "epicUnlock" ? { ...alarm, scheduledTime: Date.now() } : alarm));
            const check = alarmOf(app, "checkFreeGames").scheduledTime;
            await app.run({ args: ["--scheduled"], storage: { "lootnap:alarms": again } });
            const wait = alarmOf(app, "epicUnlock").scheduledTime - Date.now();
            ok(wait > 5.9 * DAY && wait < 6.1 * DAY, `the next unlock's alarm is ${wait} ms ahead`);
            equal(alarmOf(app, "checkFreeGames").scheduledTime, check, "a look that made no check puts off none");
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "an announced game that became free during a night asleep",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            equal((await app.run({ args: ["--scheduled"], storage: announced("Lantern Keeper", 5, due()) })).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
            equal(alarmOf(app, "epicUnlock"), undefined);
        },
    },
    {
        name: "four Epic games in one run",
        isLong: true,
        async play({ store, app, server }) {
            const titles = ["Amber Tide", "Cinder Vale", "Lantern Keeper", "Moss and Iron"];
            store.games = titles.map((title) => epicGame(title));
            const { claimed, summary } = await app.run();
            deepEqual(claimed, titles, summary);
            deepEqual(store.orders.toSorted(), store.games.map(({ slug }) => slug));
            const orders = server.requests.filter(({ path }) => path === "/purchase/confirm").map(({ at }) => at);
            // Upstream lets three through in 5 minutes. A few seconds of a click are not in what the store sees.
            ok(orders[3] - orders[0] > 5 * MINUTE - 5000, `the fourth order came ${orders[3] - orders[0]} ms after the first`);
        },
    },
    {
        name: "Get leads to the sign-in page, renewed",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.isSessionOld = true;
            store.isRenewable = true;
            const { summary, events } = await app.run({ storage: { "local:epicLoggedIn": true } });
            equal(summary, "claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, true);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "Get leads to the sign-in page, not renewed",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.isSessionOld = true;
            const storage = { ...due(), "local:epicLoggedIn": true };
            const { summary, events } = await app.run({ args: ["--scheduled"], storage });
            equal(summary, "not signed in, so not claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, false);
            equal(app.stored()["local:epicLoggedIn"], false);
            deepEqual(app.stored()["local:epicClaimAttempts"] ?? {}, {});
            deepEqual(store.orders, []);
        },
    },
    {
        name: "signed out and renewed",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.clear();
            store.isRenewable = true;
            const { summary, events } = await app.run({ storage: { "local:epicLoggedIn": true } });
            equal(summary, "claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, true);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "signed out and renewed with Google",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.clear();
            store.isKnownToGoogle = true;
            await signInWithGoogle(app);
            // Epic ends such a sign-in after 8 hours. Google's own goes on.
            store.signedIn.clear();
            const { summary, events } = await app.run({ args: ["--scheduled"], storage: due() });
            equal(summary, "claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, true);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
    {
        name: "signed out, and Google asks who it is",
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.clear();
            store.isKnownToGoogle = true;
            await signInWithGoogle(app);
            store.signedIn.clear();
            store.isKnownToGoogle = false;
            // Not Google's own page: Windows asks there for an icon too.
            const presses = () => server.requests.filter(({ path }) => path === "/id/login/google/forward").length;
            const before = presses();
            const { summary, events } = await app.run({ args: ["--scheduled"], storage: due() });
            equal(summary, "not signed in, so not claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, false);
            equal(presses() - before, 1, "the button is pressed once");
            equal(app.stored()["local:epicLoggedIn"], false);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "signed out and not renewed",
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.clear();
            const { summary, events } = await app.run({ storage: { "local:epicLoggedIn": true } });
            equal(summary, "not signed in, so not claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, false);
            deepEqual(store.orders, []);
            ok(!server.requests.some(({ path }) => path.startsWith("/id/login/google")), "the user never signed in that way");
        },
    },
];
