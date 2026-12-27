// How many pages are open at once, since each costs the user memory: Epic's alone takes more than the rest of Lootnap together.

import { deepEqual, equal, ok } from "node:assert/strict";
import { due, epicGame, freebie, hash } from "../made-up.mjs";

/** One page may need a moment to go while the next one is already there. */
const CHANGEOVER_MS = 1000;

const isRequestPage = ({ path }) => path === "/robots.txt";
const nameOf = ({ host, path }) => host + path;
const isOpenWith = (one, other) => Math.min(one.until ?? Infinity, other.until ?? Infinity) - Math.max(one.from, other.from) > CHANGEOVER_MS;

/** The stores' pages that were open beside each other. */
function pairs({ pages }) {
    const shown = pages.filter((page) => !isRequestPage(page));
    return shown.flatMap((one, index) => shown.slice(index + 1).filter((other) => isOpenWith(one, other)).map((other) => `${nameOf(one)} + ${nameOf(other)}`));
}

const pageOf = ({ pages }, slug) => pages.find(({ path }) => path === `/${slug}`);

const ALL_STORES = {
    "local:steamCheck": true, "local:gogCheck": true, "local:indieGalaCheck": true, "local:primeGamingCheck": true,
    "local:primeGamingClaimAmazonGames": true,
};

/** A game in each store. IndieGala's and Steam's take longer than upstream waits before it opens the next. */
function fill(store) {
    store.games = [epicGame("Lantern Keeper")];
    store.steamGames = [["Copper Tide", 101], ["Night Orchard", 202]]
        .map(([title, appId]) => ({ title, slug: title.toLowerCase().replaceAll(" ", "-"), appId, subId: appId * 10, price: 0, listedPrice: 0 }));
    store.giveaway = { title: "Velvet Comet", slug: "velvet_comet" };
    store.freebies = [freebie("Paper Harbor", { claimMs: 6000 }), freebie("Tin Orchard", { claimMs: 6000 })];
    store.offers = [{ title: "Amber Relay", slug: "amber-relay-aga", id: `amzn1.pg.item.${hash("Amber Relay")}` }];
}
const EVERY_GAME = ["Amber Relay", "Copper Tide", "Lantern Keeper", "Night Orchard", "Paper Harbor", "Tin Orchard", "Velvet Comet"];
const EVERY_ORDER = ["amber-relay-aga", "copper-tide", "lantern-keeper", "night-orchard", "paper-harbor", "tin-orchard", "velvet_comet"];

export const cases = [
    {
        name: "pages at once: signed out and renewed",
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper")];
            store.signedIn.clear();
            store.isRenewable = true;
            equal((await app.run({ storage: { "local:epicLoggedIn": true } })).summary, "claimed: Lantern Keeper");
            deepEqual(store.orders, ["lantern-keeper"]);
            deepEqual(pairs(server), []);
        },
    },
    {
        name: "pages at once: signed out and not renewed",
        async play({ store, app, server }) {
            store.games = [epicGame("Lantern Keeper"), epicGame("Moss and Iron")];
            store.signedIn.clear();
            const { summary, events } = await app.run({ args: ["--scheduled"], storage: { ...due(), "local:epicLoggedIn": true } });
            // Upstream opens no second page once the first one said so.
            equal(summary, "not signed in, so not claimed: Lantern Keeper");
            equal(events.find(({ event }) => event === "renewal_ended")?.renewed, false);
            equal(app.stored()["local:epicLoggedIn"], false);
            // It is tried again at the first run after a sign-in.
            deepEqual(app.stored()["local:epicClaimAttempts"] ?? {}, {});
            deepEqual(pairs(server), []);
        },
    },
    {
        name: "pages at once: a page for requests goes once it has answered",
        async play({ store, app, server }) {
            store.freebies = [freebie("Paper Harbor", { claimMs: 6000 }), freebie("Tin Orchard", { claimMs: 6000 })];
            deepEqual((await app.run()).claimed, ["Paper Harbor", "Tin Orchard"]);
            const asked = server.pages.filter(isRequestPage);
            ok(asked.length > 0, "no page for requests was seen");
            const last = pageOf(server, "tin-orchard");
            deepEqual(asked.filter(({ until }) => until === null || until > last.until).map(nameOf), []);
        },
    },
    {
        name: "pages at once: a store in trouble is asked again from the same page",
        async play({ store, app, server }) {
            store.freebies = [freebie("Paper Harbor")];
            // As often as upstream asks again, each time after a longer wait.
            store.freebiesBusy = 3;
            deepEqual((await app.run()).claimed, ["Paper Harbor"]);
            const asked = server.requests.filter(({ host }) => host === "freebies.indiegala.com");
            const lists = asked.filter(({ path }) => path === "/");
            equal(lists.length, 4);
            equal(asked.filter(({ path, at }) => path === "/robots.txt" && at < lists.at(-1).at).length, 1, "pages loaded to ask from");
        },
    },
    {
        name: "pages at once: every store, Claim now",
        isSlow: true,
        async play({ store, app, server }) {
            fill(store);
            deepEqual((await app.run({ storage: ALL_STORES })).claimed, EVERY_GAME);
            deepEqual(store.orders.toSorted(), EVERY_ORDER);
            deepEqual(pairs(server), []);
        },
    },
    {
        name: "pages at once: every store, scheduled",
        isSlow: true,
        async play({ store, app, server }) {
            fill(store);
            deepEqual((await app.run({ args: ["--scheduled"], storage: { ...due(), ...ALL_STORES } })).claimed, EVERY_GAME);
            deepEqual(store.orders.toSorted(), EVERY_ORDER);
            deepEqual(pairs(server), []);
        },
    },
    {
        name: "pages at once: a page that lists does not hold up its games",
        async play({ store, app, server }) {
            store.freebies = [freebie("Paper Harbor", { claimMs: 6000 }), freebie("Tin Orchard", { claimMs: 6000 })];
            // Upstream then opens the store's own page, which hands over the list and waits until the games' pages were opened.
            store.freebiesRefused = 1;
            deepEqual((await app.run()).claimed, ["Paper Harbor", "Tin Orchard"]);
            deepEqual(store.orders, ["paper-harbor", "tin-orchard"]);
            const [list, first, second] = ["", "paper-harbor", "tin-orchard"].map((slug) => pageOf(server, slug));
            ok(first.from - list.from < 30_000, `the first game's page came ${first.from - list.from} ms after the list's`);
            ok(!isOpenWith(first, second), "the games' pages were open beside each other");
        },
    },
    {
        name: "pages at once: a page that stays holds up the others only once",
        isSlow: true,
        async play({ store, app, server }) {
            const titles = ["Paper Harbor", "Tin Orchard", "Reed Lantern"];
            store.freebies = [freebie("Stuck Gate", { claimMs: Infinity }), ...titles.map((title) => freebie(title))];
            await app.run({ when: ({ claimed }) => claimed === titles.length, then: app.kill });
            deepEqual(store.orders, ["paper-harbor", "tin-orchard", "reed-lantern"]);
            const [stuck, first, , last] = ["stuck-gate", "paper-harbor", "tin-orchard", "reed-lantern"].map((slug) => pageOf(server, slug));
            ok(first.from - stuck.from < 90_000, `the next page came ${first.from - stuck.from} ms later`);
            ok(last.from - first.from < 45_000, `the two after it took ${last.from - first.from} ms`);
        },
    },
];
