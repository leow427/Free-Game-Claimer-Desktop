// The "What's new" card, which tells everyone who updated what this version brought (page/whats-new.ts).

import { ok } from "node:assert/strict";
import { readFileSync } from "node:fs";
import { epicGame, rested } from "../made-up.mjs";
import { until } from "../user.mjs";

const MAIN = "Lootnap";
const VERSION = readFileSync(new URL("../../Cargo.toml", import.meta.url), "utf8").match(/^version = "(.+)"$/m)[1];
const TITLE = `What's new in ${VERSION}`;
// A line of the extension's own.
const EXTENSIONS = "Hide games you don't want to see";

const afterUpdate = (name, seen, check) => ({
    name,
    // There the window is a page, with the same card in it.
    isElsewhere: Boolean(process.env.LOOTNAP_CONTAINER),
    async play({ store, app }) {
        store.games = [epicGame("Lantern Keeper")];
        const { user } = app;
        app.start([], { ...rested(), ...seen });
        const main = await user.window(MAIN, 60_000);
        await user.reads(main, TITLE);
        check(await user.read(main));
        await user.click(main, "Got it");
        await until("no card any more", async () => !(await user.read(main)).includes(TITLE));
        await user.click(main, "Claim now");
        await user.reads(main, "Check finished: claimed: Lantern Keeper.", 3 * 60_000);
        await user.close(main);
        await user.gone(MAIN);
        await user.choose("Open Lootnap");
        const again = await user.window(MAIN);
        await user.reads(again, "1 game claimed");
        ok(!(await user.read(again)).includes(TITLE), "it came back");
    },
});

export const cases = [
    afterUpdate("an update says once what is new", { "local:whatsNewSeen": "4.4" }, (card) => ok(!card.includes(EXTENSIONS), card)),
    afterUpdate("an update also says what is new in the extension, if nobody read it", {}, (card) => ok(card.includes(EXTENSIONS), card)),
];
