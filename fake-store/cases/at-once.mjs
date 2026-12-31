// Several copies of the app that start in the same moment: all their windows want the front, and each still has to show its page.

import { App } from "../app.mjs";
import { until } from "../user.mjs";

const COPIES = 4;
// On Windows 2 of 100 stayed white (src/alt_key.rs). This many leave 1 chance in 50 to miss that.
const ROUNDS = 50;

export const cases = [
    {
        name: "windows that open at once all show their page",
        isLong: true,
        isAlone: true,
        async play({ store, app }) {
            store.signedIn.clear();
            let blank = 0;
            for (let round = 0; round < ROUNDS; round++) {
                const { exe: program, work, name, server } = app;
                const copies = await Promise.all(Array.from({ length: COPIES }, (_, copy) => App.make({ program, work, number: `${name.split("-").at(-1)}-${round}-${copy}`, server })));
                const runs = copies.map((copy) => copy.start(["signin", "epic"], { "local:epicLoggedIn": false }));
                const loaded = await Promise.allSettled(runs.map((run) => until("the page in the log", () => run.events().some(({ event }) => event === "page"), 40_000)));
                blank += loaded.filter(({ status }) => status === "rejected").length;
                await Promise.all(copies.map((copy) => copy.stop()));
                // Not waited for: WebView2 may hold its files for a while.
                for (const copy of copies) copy.remove();
            }
            if (blank > 0) throw new Error(`${blank} of ${ROUNDS * COPIES} windows stayed blank`);
        },
    },
];
