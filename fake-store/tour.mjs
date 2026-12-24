// For a fake user: an agent (or a person) who knows only that FGCD gets free games, and sees only what somebody at the computer
// sees. It writes down steps, this plays them in a newly installed FGCD, and after each one there are a picture of the
// screen and its words in target/tour/. From those it decides on the next step and plays them all again.
//
// The file with the steps is a list of lists:
//   ["start"]                          starts FGCD, as from the Start menu or the Applications folder
//   ["click", window, label]           `window`: a part of its title
//   ["type", window, field, text]
//   ["close", window]
//   ["menu", ...path]                  a click in the menu, such as ["menu", "Sign in", "Steam"]
//   ["wait", seconds]

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { epicGame, freebie } from "./made-up.mjs";
import { wayIn } from "./way-in/index.mjs";

const out = join(import.meta.dirname, "..", "target", "tour");
/** Long enough for a window to open and a page to load. */
const REST_MS = 4000;

const line = ({ label, isEnabled, isChecked, items }, depth = 1) =>
    [`${"  ".repeat(depth)}${isChecked ? "[x] " : ""}${label}${isEnabled ? "" : " (grey)"}`, ...items.flatMap((item) => line(item, depth + 1))];

export const tour = (file) => ({
    name: "a tour",
    async play({ store, app }) {
        store.signedIn.clear();
        store.games = [epicGame("Lantern Keeper"), epicGame("Moss and Iron", { captchaMs: 24 * 60 * 60_000 })];
        store.freebies = [freebie("Paper Harbor")];
        rmSync(join(app.dir, "storage.json"));
        rmSync(out, { recursive: true, force: true });
        mkdirSync(out, { recursive: true });
        const { user } = app;
        const does = {
            start: () => void app.start([]),
            click: async (window, label) => user.click(await user.window(window), label),
            type: async (window, field, text) => user.type(await user.window(window), field, text),
            close: async (window) => user.close(await user.window(window)),
            menu: (...path) => user.choose(...path),
            wait: (seconds) => wait(seconds * 1000),
        };
        for (const [number, [name, ...rest]] of JSON.parse(readFileSync(file, "utf8")).entries()) {
            const told = [user.notices.length, user.opened.length];
            const problem = await Promise.resolve(does[name](...rest)).then(() => "", ({ message }) => `This did not work: ${message}\n`);
            await wait(REST_MS);
            const at = join(out, String(number + 1).padStart(2, "0"));
            await wayIn.picture(`${at}.png`);
            const menu = await user.menu().catch(() => []);
            const notices = user.notices.slice(told[0]).map(({ title, body }) => `  ${title}: ${body}`);
            const opened = user.opened.slice(told[1]).map((page) => `  ${page}`);
            writeFileSync(`${at}.txt`, [
                `Step ${number + 1}: ${[name, ...rest].join(" | ")}\n${problem}`,
                await user.describe({ isWhole: true }),
                "\nNew notifications", ...notices, "\nOpened in the browser", ...opened, "\nThe menu", ...menu.flatMap((item) => line(item)), "",
            ].join("\n"));
        }
    },
});
