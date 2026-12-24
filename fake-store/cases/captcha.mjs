// Epic's captcha: whether the user is told, finds it and can solve it, and what FGCD does while nobody does.

import { deepEqual, equal, ok } from "node:assert/strict";
import { HOUR, epicGame } from "../made-up.mjs";
import { until } from "../user.mjs";

/** What a person has to go by while a captcha waits. */
async function isShown(app, title) {
    const { user } = app;
    const notice = await user.notice("FGCD needs you", 60_000);
    equal(notice.body, `${title}: the store shows a captcha. Its window is in front.`);
    const window = await until("the captcha's window in front", async () => (await user.windows()).find(({ isOnTop }) => isOnTop));
    await user.reads(window, "solve the captcha and the claim will finish by itself");
    app.show("a captcha");
    return window;
}

export const cases = [
    {
        name: "a captcha the user solves",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { captchaMs: 24 * HOUR })];
            const run = app.start(["claim"]);
            const window = await isShown(app, "Lantern Keeper");
            await app.user.click(window, "I am human");
            const { summary, events } = await run.result();
            equal(summary, "claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "attempt_ended")?.captcha_passed, true);
            deepEqual([store.orders, app.user.notices.length], [["lantern-keeper"], 1]);
        },
    },
    {
        name: "a captcha whose window the user closes",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { captchaMs: 24 * HOUR }), epicGame("Moss and Iron")];
            const run = app.start(["claim"]);
            await app.user.close(await isShown(app, "Lantern Keeper"));
            const { summary, claimed } = await run.result();
            ok(summary.includes("a captcha needs you: Lantern Keeper"), summary);
            deepEqual([claimed, store.orders], [["Moss and Iron"], ["moss-and-iron"]]);
        },
    },
    {
        name: "a captcha that stays",
        isLong: true,
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { captchaMs: 24 * HOUR })];
            const { summary, events } = await app.run();
            equal(summary, "a captcha needs you: Lantern Keeper");
            ok(events.some(({ event }) => event === "needs_user"));
            deepEqual([store.orders, store.clicks], [[], []]);
        },
    },
    {
        name: "a captcha that goes away",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper", { captchaMs: 15_000 })];
            const { summary, events } = await app.run();
            equal(summary, "claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "attempt_ended")?.captcha_passed, true);
            deepEqual(store.orders, ["lantern-keeper"]);
        },
    },
];
