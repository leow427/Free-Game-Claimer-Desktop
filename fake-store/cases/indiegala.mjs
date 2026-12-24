// IndieGala.

import { deepEqual, equal } from "node:assert/strict";
import { freebie } from "../made-up.mjs";

export const cases = [
    {
        name: "one IndieGala game",
        async play({ store, app }) {
            store.freebies = [freebie("Paper Harbor")];
            equal((await app.run()).summary, "claimed: Paper Harbor");
            deepEqual(store.orders, ["paper-harbor"]);
        },
    },
];
