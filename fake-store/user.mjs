// The test user: what a person at the computer sees of Lootnap (its windows, its notifications, its menu) and does there. A
// part loaded into each process of the test copy (way-in/user.m on macOS) connects to this and answers, one line of JSON each way:
//   its first line            { process: "claim", pid }        the command it was started with, or "tray"
//   a notification            { notice: { title, body } }      instead of showing it, so a test leaves none behind
//   a page for the browser    { opened: "https://..." }        instead of opening it
//   a question of this end    { id, do: "windows" }            -> [{ id, title, isVisible, isFocused, isOnTop }], on Linux with isInFront
//                             { id, do: "script", window, script }  -> what the page's script gives, or null before there is a page
//                             { id, do: "close", window }      as a click on its close button
//                             { id, do: "menu" }               -> [{ label, isEnabled, isChecked, items }]
//                             { id, do: "choose", path }       a click on an item, by the labels that lead to it
//   its answer                { id, value } or { id, error }

import { createServer } from "node:net";
import { createInterface } from "node:readline";
import { setTimeout as wait } from "node:timers/promises";
import * as hands from "./hands.mjs";

const ANSWER_MS = 10_000;

/** Waits until `look` gives something, and says `what` was missing if it never does. */
export async function until(what, look, ms = 30_000, restMs = 100) {
    for (const end = Date.now() + ms; ;) {
        const found = await look();
        if (found) return found;
        if (Date.now() > end) throw new Error(`waited ${ms / 1000} s in vain: ${what}`);
        await wait(restMs);
    }
}

class Process {
    #questions = new Map();
    #count = 0;

    constructor(socket, { process, pid }) {
        Object.assign(this, { socket, name: process, pid });
    }

    hear({ id, value, error }) {
        const { resolve, reject } = this.#questions.get(id) ?? {};
        this.#questions.delete(id);
        if (error === undefined) resolve?.(value);
        else reject?.(new Error(error));
    }

    ask(question) {
        const id = ++this.#count;
        return new Promise((resolve, reject) => {
            const limit = setTimeout(() => reject(new Error(`${this.name} did not answer: ${question.do}`)), ANSWER_MS);
            this.#questions.set(id, {
                resolve: (value) => { clearTimeout(limit); resolve(value); },
                reject: (error) => { clearTimeout(limit); reject(error); },
            });
            this.socket.write(`${JSON.stringify({ id, ...question })}\n`);
        });
    }

    leave() {
        for (const { reject } of this.#questions.values()) reject(new Error(`${this.name} has ended`));
    }
}

class User {
    /** Every notification so far, in order: { title, body }. */
    notices = [];
    /** Every page Lootnap wanted to open in the browser. */
    opened = [];
    processes = new Set();

    /** All windows a person could see now, each with the `process` it belongs to. */
    async windows() {
        const all = await Promise.all([...this.processes].map(async (process) => {
            const windows = await process.ask({ do: "windows" }).catch(() => []);
            return windows.map((window) => ({ ...window, process }));
        }));
        return all.flat().filter(({ isVisible }) => isVisible);
    }

    /** The window with `part` in its title, once there is one. */
    window(part, ms) {
        return until(`a window titled "${part}"`, async () => (await this.windows()).find(({ title }) => title.includes(part)), ms);
    }

    /** The same once it is in front of every other. On Linux one that is in use may still be behind another. */
    front(part, ms) {
        const is = ({ title, isFocused, isInFront = isFocused }) => title.includes(part) && isInFront;
        return until(`the window titled "${part}" in front`, async () => (await this.windows()).find(is), ms);
    }

    /** Once no window has `part` in its title any more. */
    gone(part, ms) {
        return until(`no window titled "${part}"`, async () => !(await this.windows()).some(({ title }) => title.includes(part)), ms);
    }

    notice(part, ms) {
        return until(`a notification with "${part}"`, () => this.notices.find(({ title, body }) => `${title}\n${body}`.includes(part)), ms);
    }

    #inPage = ({ process, id }, hand, ...args) =>
        process.ask({ do: "script", window: id, script: `(${hands.page})(${JSON.stringify([hand, ...args])})` });

    /** The text a person can read in the window's page, if there is one yet. */
    read = async (window) => await this.#inPage(window, "read") ?? "";

    /** Once the page shows it. */
    reads(window, text, ms) {
        return until(`"${text}" in the window`, async () => (await this.read(window)).includes(text), ms);
    }

    /** Clicks what has that label, once it is there and nothing covers it. */
    click(window, label, ms) {
        return until(`a click on "${label}"`, () => this.#inPage(window, "click", label), ms);
    }

    /** Types into the field with that label, placeholder or name. */
    type(window, label, text, ms) {
        return until(`typing into "${label}"`, () => this.#inPage(window, "type", label, text), ms);
    }

    /** The middle of what has that label or name, as { x, y } in the page. */
    place(window, name, ms) {
        return until(`"${name}" to click on`, () => this.#inPage(window, "place", name), ms);
    }
    /** Solves the captcha of `there`, a store's window on the server, in `window`, which shows a picture of it. */
    solveInPicture(window, server, there) {
        let before;
        return until("a click on the captcha in the picture", async () => {
            const place = await server.place(there, "I am human");
            const isStill = before?.x === place.x && before.y === place.y;
            before = place;
            return isStill && this.#inPage(window, "clickInPicture", place);
        }, 60_000, 300);
    }

    /** Once the cursor is in that field and `text` is all there is in it. */
    holds(window, name, text) {
        return until(`"${text}" in "${name}"`, async () => (await this.#inPage(window, "typed", name)) === text);
    }

    /** The windows and their pages in words, for the log of a case that failed. */
    async describe() {
        const windows = await Promise.all((await this.windows()).map(async (window) => {
            const text = await this.read(window).catch(({ message }) => message);
            const marks = [window.isOnTop && "on top", window.isFocused && "in use", window.isInFront && "in front"].filter(Boolean).join(", ");
            return `[${window.title}] ${marks}\n    ${text.slice(0, 600)}`;
        }));
        const notices = this.notices.map(({ title, body }) => `${title}: ${body}`);
        const processes = [...this.processes].map(({ name, pid }) => `${name} (${pid})`);
        return `Processes: ${processes.join(", ")}\n\nWindows\n${windows.join("\n")}\n\nNotifications\n${notices.join("\n")}`;
    }

    close = ({ process, id }) => process.ask({ do: "close", window: id });

    /** Puts the window away without closing it, and takes it out again. */
    leave = ({ process, id }) => process.ask({ do: "leave", window: id });
    comeBack = ({ process, id }) => process.ask({ do: "back", window: id });

    /** Presses and releases Alt, in whatever window is in use. Only Windows has a meaning for that. */
    tapAlt = ({ process }) => process.ask({ do: "alt" });

    #tray = () => until("the app's icon", () => [...this.processes].find(({ name }) => name === "tray"));

    menu = async () => (await this.#tray()).ask({ do: "menu" });

    /** choose("Sign in", "Steam"). */
    choose = async (...path) => (await this.#tray()).ask({ do: "choose", path });
}

/** Nothing for half a line, as a process leaves it that ends while it writes. */
function parse(line) {
    try {
        return JSON.parse(line);
    } catch {
        console.error(`the test user did not understand: ${line.slice(0, 200)}`);
        return null;
    }
}

export async function startUser() {
    const user = new User();
    const server = createServer((socket) => {
        let own;
        // A copy that was killed. The lines' reader passes the same error on.
        socket.on("error", () => {});
        createInterface({ input: socket }).on("error", () => {}).on("line", (line) => {
            const said = parse(line);
            if (!said) return;
            if (said.notice) user.notices.push(said.notice);
            else if (said.opened) user.opened.push(said.opened);
            else if (own) own.hear(said);
            else user.processes.add(own = new Process(socket, said));
        });
        socket.on("close", () => {
            user.processes.delete(own);
            own?.leave();
        });
    });
    await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
    user.port = server.address().port;
    // Also ends a claim run the app started, which outlives it.
    user.stop = () => {
        server.close();
        for (const { pid, socket } of user.processes) {
            try {
                process.kill(pid, "SIGKILL");
            } catch {
                // It has just ended.
            }
            socket.destroy();
        }
    };
    return user;
}
