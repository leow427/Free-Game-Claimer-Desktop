// Epic Games: one claim after another, and what can come between.

import { deepEqual, equal } from "node:assert/strict";
import { epicGame } from "../made-up.mjs";

export const cases = [
    {
        name: "the store gone between two games",
        isSlow: true,
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper"), epicGame("Moss and Iron")];
            const { summary } = await app.run({ when: ({ claimed }) => claimed === 1, then: server.stop });
            equal(summary, "claimed: Lantern Keeper; not tried, its page did not load or answer: Moss and Iron; could not reach IndieGala");
            await server.restart();
            deepEqual((await app.run()).claimed, ["Moss and Iron"]);
            deepEqual(store.orders, ["lantern-keeper", "moss-and-iron"]);
        },
    },
    {
        name: "the store gone during a checkout",
        isSlow: true,
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            const isAtCheckout = () => server.requests.some(({ path }) => path === "/purchase/preview");
            const { claimed } = await app.run({ when: isAtCheckout, then: server.stop });
            deepEqual([claimed, store.orders], [[], []]);
            await server.restart();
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
        name: "signed out and not renewed",
        async play({ store, app }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.clear();
            const { summary, events } = await app.run({ storage: { "local:epicLoggedIn": true } });
            equal(summary, "not signed in, so not claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, false);
            deepEqual(store.orders, []);
        },
    },
];
