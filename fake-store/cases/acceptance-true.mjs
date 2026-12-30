// What Lootnap says is so at the moment the user reads it, and what it offers leads somewhere (the audit of Dec 30 2026).

import { deepEqual, ok } from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { setTimeout as wait } from "node:timers/promises";
import { Visitor } from "../browser.mjs";
import { HOUR, due, epicGame, rested } from "../made-up.mjs";
import { until } from "../user.mjs";

const RUN_MS = 3 * 60_000;
const DAY = 24 * HOUR;
const isElsewhere = Boolean(process.env.LOOTNAP_CONTAINER);
const ago = (ms) => new Date(Date.now() - ms).toISOString();
const plain = (text) => text.replace(/\s+/g, " ");

const CODE = "MADEUP7D62AF07ADCE";
const OFFER = { title: "Silver Burrow", slug: "silver-burrow-gog", id: "amzn1.pg.item.made-up", code: CODE };
/** As a run leaves a code that it could not redeem. */
const withCode = () => ({
    ...rested(), "local:primeGamingCheck": true, "local:primeGamingClaimGog": true, "local:pendingRedemptions": [{
        code: CODE, platform: "GOG", title: OFFER.title, addedAt: ago(HOUR), redeemUrl: "https://www.gog.com/en/redeem?extRedeem=5b1f0c0e-8a55-4f0c-9b9e-6f1f0f6a7c11",
    }],
});
const codesLeft = (app) => (app.stored()["local:pendingRedemptions"] ?? []).map(({ code }) => code);

const menuSays = (user, what, matches, ms = RUN_MS) => until(what, async () => (await user.menu()).find(({ label }) => matches(label)), ms, 1000);

/** The process that serves the page. It has no window in the container, so the test user does not know it. */
const servingPage = (parent) => Number(readdirSync("/proc").filter((name) => /^\d+$/.test(name)).find((pid) => {
    try {
        return readFileSync(`/proc/${pid}/status`, "utf8").includes(`\nPPid:\t${parent}\n`) && readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0")[1] === "window";
    } catch {
        // It has ended meanwhile.
        return false;
    }
}));

/** The page of the server, with somebody in front of it. Before the first run no store is asked. */
const onPage = (name, kind, storage, play) => ({
    name: `what it says is true: ${name}`,
    isElsewhere: !isElsewhere,
    isAlone: true,
    asksNobody: true,
    async play({ app, ...rest }) {
        const run = app.start([], { ...storage(), "lootnap:sessionsOf": app.sessionsOf });
        const visitor = await Visitor.arrive(app, kind);
        try {
            await visitor.signIn();
            await play({ app, run, visitor, ...rest });
        } catch (error) {
            await visitor.picture(`failed at ${name}`).catch(() => {});
            throw error;
        } finally {
            await visitor.leave();
        }
    },
});

export const cases = [
    {
        name: "what it says is true: the last check, and the last claim before it",
        isElsewhere,
        async play({ store, app }) {
            store.games = [];
            const lastRun = { at: Date.now() - 5 * DAY, summary: "claimed: Juniper Road", claimed: true };
            app.start([], { ...due(), "lootnap:lastRun": lastRun });
            await app.user.window("Lootnap", 60_000);
            await menuSays(app.user, "the check of just now and the claim of five days ago", (label) =>
                ["less than an hour ago", "5 days ago", "Juniper Road"].every((part) => label.includes(part)));
        },
    },
    {
        name: "what it says is true: a store that refuses has not nothing to claim",
        async play({ store, app }) {
            store.games = [];
            store.isSteamRefusing = true;
            const { summary } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:steamCheck": true } });
            ok(summary.includes("could not check Steam"), summary);
            // Steam is left alone for most of a day then. That is no answer either.
            const again = await app.run({ args: ["--scheduled"], storage: due() });
            ok(again.summary.includes("could not check Steam"), again.summary);
        },
    },
    {
        name: "what it says is true: a check that died",
        isElsewhere,
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper", { isDead: true })];
            app.start([], due());
            await app.user.window("Lootnap", 60_000);
            const claim = await until("the check", () => [...app.user.processes].find(({ name }) => name === "claim"), 60_000);
            await until("the game's page", () => server.requests.some(({ path }) => path.endsWith("/p/lantern-keeper")), 60_000);
            process.kill(claim.pid, "SIGKILL");
            await menuSays(app.user, "that the check stopped", (label) => label.includes("unexpectedly"), 30_000);
        },
    },
    {
        name: "what it says is true: only a person gets past Epic's gate, so it asks at once",
        isElsewhere,
        async play({ store, app }) {
            store.games = [epicGame("Grim Harbor", { hasGate: true })];
            app.start([], due());
            await app.user.close(await app.user.window("Lootnap", 60_000));
            await app.user.notice("Grim Harbor needs you", RUN_MS);
            ok(!(await app.user.windows()).some(({ isOnTop }) => isOnTop), "the store's window came up by itself");
            await until("the item to choose", async () => (await app.user.menu()).some(({ label, isEnabled }) => label === "Claim Grim Harbor" && isEnabled), RUN_MS, 1000);
            await app.user.choose("Claim Grim Harbor");
            const window = await until("the gate in front", async () => (await app.user.windows()).find(({ isOnTop }) => isOnTop), 60_000);
            await app.user.click(window, "Continue");
            await app.user.notice("Check finished: claimed: Grim Harbor.", RUN_MS);
            deepEqual(store.orders, ["grim-harbor"]);
        },
    },
    {
        name: "what it offers works: Try again redeems a code",
        isElsewhere,
        async play({ store, app }) {
            store.offers = [OFFER];
            app.start([], withCode());
            const main = await app.user.window("Lootnap", 60_000);
            await app.user.reads(main, "Codes to redeem yourself");
            await app.user.click(main, "Try again");
            await until("the game at GOG", () => store.orders.includes(OFFER.slug), 60_000);
            await until("no code left", () => codesLeft(app).length === 0, 30_000);
            deepEqual(app.user.opened, []);
            ok(!app.output.includes(CODE), "the code is in the output");
        },
    },
    {
        name: "what it offers works: a code redeemed that way is among the claimed games, once",
        async play({ store, app }) {
            store.games = [];
            const message = { target: "background", action: "claimConfirmed", data: { platform: "Prime Gaming", title: OFFER.title, store: "GOG" } };
            const redeemed = [{ message, sender: { url: "https://www.gog.com/en/redeem" } }];
            const counted = () => {
                const { "local:counter": count, "local:claimHistory": history, "lootnap:redeemed": left } = app.stored();
                return [count, history?.filter(({ title }) => title === OFFER.title).length, left ?? null];
            };
            await app.run({ args: ["--scheduled"], storage: { ...due(), "local:counter": 4, "lootnap:redeemed": redeemed } });
            deepEqual(counted(), [5, 1, null]);
            await app.run({ args: ["--sign-ins"], storage: {} });
            deepEqual(counted(), [5, 1, null]);
        },
    },
    {
        name: "what it offers works: Try again while signed out of GOG",
        isElsewhere,
        async play({ store, app }) {
            store.offers = [OFFER];
            store.signedIn.delete("gog");
            app.start([], withCode());
            const main = await app.user.window("Lootnap", 60_000);
            await app.user.click(main, "Try again");
            const window = await until("GOG's page for codes", async () => {
                const others = (await app.user.windows()).filter(({ id, process }) => id !== main.id || process !== main.process);
                for (const other of others) if ((await app.user.read(other)).includes("Redeem a code")) return other;
            }, 60_000);
            // The user has to have time to sign in there.
            await wait(20_000);
            ok((await app.user.windows()).some(({ id, process }) => id === window.id && process === window.process), "the window went away");
            deepEqual([codesLeft(app), app.user.opened, store.orders], [[CODE], [], []]);
        },
    },
    {
        name: "what it offers works: the window's way to link Epic at Amazon",
        isElsewhere,
        async play({ store, app }) {
            store.offers = [{ title: "Cobalt Garden", slug: "cobalt-garden-epic", id: "amzn1.pg.item.cobalt" }];
            await app.run({ storage: { "local:primeGamingCheck": true, "local:primeGamingClaimEpic": true } });
            app.start([], rested());
            const main = await app.user.window("Lootnap", 60_000);
            await app.user.click(main, "Needs you");
            await app.user.click(main, "Open");
            await until("Lootnap's own window for it", async () => (await app.user.windows()).some(({ process }) => process.name === "open"), 60_000);
            deepEqual(app.user.opened, []);
        },
    },
    onPage("the page still says that a store had a problem", {}, () => {
        const problem = { lastOkAt: ago(2 * DAY), lastError: { problem: "changed", detail: "made up", at: ago(HOUR) } };
        return {
            ...rested(), "local:gogCheck": true, "local:gogLoggedIn": true, "local:epicLoggedIn": true, "local:indieGalaLoggedIn": true,
            "local:gogHealth": problem, "local:indieGalaHealth": problem, "lootnap:badge": "!",
        };
    }, async ({ visitor }) => {
        const headline = () => visitor.page.locator(".web-state h2").innerText();
        await visitor.reads("A store had a problem", 60_000);
        await wait(5_000);
        ok((await headline()).includes("A store had a problem"), await headline());
        const dismiss = async () => {
            await visitor.page.getByRole("button", { name: "Store changed" }).first().click();
            await visitor.button("Dismiss").click();
        };
        await dismiss();
        await wait(3_000);
        ok((await headline()).includes("A store had a problem"), `after one of two: ${await headline()}`);
        await dismiss();
        await visitor.reads("Nothing needs you");
    }),
    onPage("the page notices that the server answers no more", {}, rested, async ({ run, visitor }) => {
        await visitor.button("Add a computer").waitFor();
        const pid = servingPage(run.child.pid);
        ok(pid, "no process serves the page");
        process.kill(pid, "SIGSTOP");
        try {
            await visitor.reads("No connection to your server", 40_000);
        } finally {
            process.kill(pid, "SIGCONT");
        }
        await until("the page as before", async () => !(await visitor.page.locator("body").innerText()).includes("No connection"), 40_000);
    }),
    onPage("the page says the server's hour in the visitor's time", { timezoneId: "America/New_York" }, () => {
        const hour = (new Date().getUTCHours() + 2) % 24;
        return { ...rested(), "local:claimFrequency": "daily", "local:claimHour": hour };
    }, async ({ visitor }) => {
        const at = new Date();
        at.setUTCHours(at.getUTCHours() + 2, 0, 0, 0);
        const theirs = plain(at.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit", timeZone: "America/New_York" }));
        await visitor.reads("server's time");
        await until(`"${theirs}" on the page`, async () => plain(await visitor.page.locator("body").innerText()).includes(theirs), 20_000);
    }),
];
