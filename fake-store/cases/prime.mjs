// Prime Gaming: offers for other shops, with and without a code, and the sign-in at Amazon.

import { deepEqual, equal, ok } from "node:assert/strict";
import { due, hash } from "../made-up.mjs";
import { ACCOUNT } from "../sign-in.mjs";

const PRIME_ON = { "local:primeGamingCheck": true };
const FOR_AMAZON = { ...PRIME_ON, "local:primeGamingClaimAmazonGames": true };
const FOR_EPIC = { ...PRIME_ON, "local:primeGamingClaimEpic": true };
const FOR_GOG = { ...PRIME_ON, "local:primeGamingClaimGog": true };

/** `shop`: how Amazon's addresses name it, such as "epic", "gog", or "aga" for the Amazon Games App. */
const offer = (title, shop, more = {}) => ({
    title, slug: `${title.toLowerCase().replaceAll(" ", "-")}-${shop}`, id: `amzn1.pg.item.${hash(title)}`, ...more,
});

export const cases = [
    {
        name: "one Prime game for the Amazon Games App",
        async play({ store, app }) {
            store.offers = [offer("Amber Relay", "aga")];
            equal((await app.run({ storage: FOR_AMAZON })).summary, "claimed: Amber Relay");
            deepEqual(store.orders, ["amber-relay-aga"]);
        },
    },
    {
        name: "a Prime game for a linked Epic account",
        async play({ store, app }) {
            store.offers = [offer("Cobalt Garden", "epic")];
            store.isEpicLinked = true;
            equal((await app.run({ storage: FOR_EPIC })).summary, "claimed: Cobalt Garden");
            deepEqual(store.orders, ["cobalt-garden-epic"]);
        },
    },
    {
        name: "a Prime game while Epic is not linked",
        async play({ store, app }) {
            store.offers = [offer("Cobalt Garden", "epic")];
            const { summary, events } = await app.run({ storage: FOR_EPIC });
            equal(summary, "needs your Epic account linked at Amazon: Cobalt Garden");
            ok(events.some(({ event }) => event === "link_needed"));
            // Where the menu's "Link your Epic account at Amazon" leads.
            equal(app.stored()["lootnap:epicLinkPage"], `https://luna.amazon.com/claims/${store.offers[0].slug}/dp/${store.offers[0].id}`);
            deepEqual(store.orders, []);
            store.isEpicLinked = true;
            // Claim now does not wait out upstream's day between two tries.
            equal((await app.run()).summary, "claimed: Cobalt Garden");
            equal(app.stored()["lootnap:epicLinkPage"] ?? null, null);
            deepEqual(store.orders, ["cobalt-garden-epic"]);
        },
    },
    {
        name: "a Prime game while Epic is not linked, scheduled",
        async play({ store, app, server }) {
            store.offers = [offer("Cobalt Garden", "epic")];
            const [{ slug, id }] = store.offers;
            const { summary } = await app.run({ args: ["--scheduled"], storage: { ...due(), ...FOR_EPIC } });
            equal(summary, "found 1 free game, claimed none");
            // Upstream reads it from Amazon's list and opens no page.
            deepEqual(server.pages.filter(({ path }) => path.startsWith(`/claims/${slug}`)), []);
            equal(app.stored()["lootnap:epicLinkPage"], `https://luna.amazon.com/claims/${slug}/dp/${id}`);
            store.isEpicLinked = true;
            deepEqual((await app.run({ args: ["--scheduled"], storage: due() })).claimed, ["Cobalt Garden"]);
            equal(app.stored()["lootnap:epicLinkPage"] ?? null, null);
            deepEqual(store.orders, ["cobalt-garden-epic"]);
        },
    },
    {
        name: "a Prime game with a GOG code",
        async play({ store, app }) {
            const code = "MADEUP7D62AF07ADCE";
            store.offers = [offer("Silver Burrow", "gog", { code })];
            equal((await app.run({ storage: FOR_GOG })).summary, "claimed: Silver Burrow");
            deepEqual(store.orders, ["silver-burrow-gog"]);
            deepEqual(app.stored()["local:pendingRedemptions"] ?? [], []);
            ok(!app.output.includes(code), "the code is in the output");
        },
    },
    {
        name: "a GOG code whose page never comes",
        async play({ store, app, server }) {
            const code = "MADEUP7D62AF07ADCE";
            store.offers = [offer("Silver Burrow", "gog", { code })];
            store.isRedeemDead = true;
            const isAsked = () => server.requests.some(({ path }) => path === "/en/redeem");
            await app.run({ storage: FOR_GOG, when: isAsked, then: () => setTimeout(app.kill, 2000) });
            // Amazon counts the offer as claimed, so nothing else would tell the user of the code.
            const kept = app.stored()["local:pendingRedemptions"] ?? [];
            deepEqual(kept.map(({ code, platform, title }) => ({ code, platform, title })), [{ code, platform: "GOG", title: "Silver Burrow" }]);
            ok(!app.output.includes(code), "the code is in the output");
        },
    },
    {
        name: "Prime signed out",
        async play({ store, app }) {
            store.offers = [offer("Amber Relay", "aga")];
            store.signedIn.delete("prime");
            equal((await app.run({ storage: FOR_AMAZON })).summary, "found 1 free game, claimed none; sign in to Prime Gaming");
            // From this the menu asks for the sign-in.
            equal(app.stored()["local:primeGamingLoggedIn"], false);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "a Prime account without Prime",
        async play({ store, app }) {
            store.offers = [offer("Amber Relay", "aga")];
            store.hasNoPrime = true;
            equal((await app.run({ storage: FOR_AMAZON })).summary, "nothing to claim");
            deepEqual([app.stored()["local:primeGamingLoggedIn"], app.stored()["local:primeGamingHasPrime"]], [true, false]);
            deepEqual(store.orders, []);
        },
    },
    {
        name: "sign in to Prime, then claim",
        async play({ store, app }) {
            store.signedIn.clear();
            store.isEpicLinked = true;
            store.offers = [offer("Cobalt Garden", "epic")];
            const run = app.start(["signin", "prime"], { "local:primeGamingCheck": false });
            const window = await app.user.window("Choose Sign in on Amazon's page, use your email and password");
            await app.user.click(window, "Sign in");
            await app.user.window("www.amazon.com - ");
            const send = async (password) => {
                await app.user.type(window, "Email or mobile phone number", ACCOUNT.email);
                await app.user.type(window, "Password", password);
                await app.user.click(window, "Sign in");
            };
            await send("a wrong one");
            await app.user.reads(window, "your email or password is wrong");
            ok(app.stored()["local:primeGamingLoggedIn"] !== true);
            await send(ACCOUNT.password);
            await app.user.window("Signed in to Prime Gaming. This window closes by itself.");
            equal(await run.ended, 0);
            const stored = app.stored();
            deepEqual(["primeGamingLoggedIn", "primeGamingCheck", "primeGamingClaimEpic"].map((key) => stored[`local:${key}`]), [true, true, true]);
            equal((await app.run()).summary, "claimed: Cobalt Garden");
            deepEqual(store.orders, ["cobalt-garden-epic"]);
        },
    },
];
