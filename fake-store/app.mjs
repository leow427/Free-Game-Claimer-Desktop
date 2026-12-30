// A copy of the ordinary app under a name and with a data folder of its own, and its processes.

import { spawn } from "node:child_process";
import { constants, copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { rm } from "node:fs/promises";
import { dirname, join } from "node:path";
import { startUser } from "./user.mjs";
import { wayIn } from "./way-in/index.mjs";

/** For one process. The slowest ordinary case takes 8 minutes: it waits until an open window asks the stores again. */
const LIMIT_MS = 12 * 60_000;
const LONG_LIMIT_MS = 25 * 60_000;
const EXE = process.platform === "win32" ? ".exe" : "";
const PREFIX = "lootnap-fake-store-";
/** The screen of another computer: container/play/startapp.sh starts it. */
const OTHER_DISPLAY = ":9";
const { version: upstreamVersion } = JSON.parse(
    readFileSync(join(import.meta.dirname, "..", "upstream", "wxt-dev-wxt", "package.json"), "utf8"));

const apps = new Set();

/** WebView2's helper processes can hold files for a while after the app is gone. Meanwhile the other cases go on. */
const remove = (dir) => rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 })
    .catch(({ code }) => console.error(`still in use: ${dir} (${code})`));

/** One process of the app: `events()` are the lines of its log so far, `ended` comes with its exit code. */
class Run {
    #output = "";
    #complaints = "";

    constructor(app, args) {
        this.child = spawn(app.exe, args, { env: app.environment(), stdio: ["ignore", "pipe", "pipe"] });
        this.child.stdout.setEncoding("utf8").on("data", (text) => { this.#output += text; });
        this.child.stderr.setEncoding("utf8").on("data", (text) => { this.#complaints += text; });
        const limit = setTimeout(() => { this.isLate = true; this.kill(); }, app.isLong ? LONG_LIMIT_MS : LIMIT_MS);
        this.ended = new Promise((resolve, reject) => {
            this.child.on("error", reject);
            this.child.on("close", (code) => {
                clearTimeout(limit);
                this.isOver = true;
                app.output += `$ lootnap ${args.join(" ")}\n${this.#output}${this.#complaints}`;
                if (this.isLate) reject(new Error("the app did not end"));
                else if (!wayIn.isLoaded(this.#complaints)) reject(new Error("the app did not take the redirect"));
                else resolve(code);
            });
        });
        // Whoever waits for it hears of it; a case may fail before anyone does.
        this.ended.catch(() => {});
    }

    kill() {
        this.isKilled = true;
        this.child.kill("SIGKILL");
    }

    events() {
        // The last part is a line still being written, or nothing.
        const lines = this.#output.split("\n").slice(0, -1);
        return lines.filter((line) => line.startsWith("{")).map((line) => JSON.parse(line));
    }

    /** What the run said at its end, and the games it says it claimed. */
    async result() {
        const code = await this.ended;
        if (code !== 0 && !this.isKilled) throw new Error(`the app ended with ${code}`);
        const summary = this.#output.match(/^lootnap claim: (.*)$/m)?.[1] ?? "";
        const claimed = summary.split("; ").find((part) => part.startsWith("claimed: "))?.slice(9).split(", ").toSorted() ?? [];
        return { summary, claimed, events: this.events() };
    }
}

export class App {
    output = "";
    display = process.env.DISPLAY;
    #runs = [];

    static async make({ program, work, number, server, isLong }) {
        const app = new App();
        app.isLong = isLong;
        app.name = `${PREFIX}${process.pid}-${number}`;
        app.work = work;
        app.dir = join(work, app.name);
        app.exe = join(app.dir, app.name + EXE);
        app.server = server;
        app.user = await startUser();
        mkdirSync(app.dir, { recursive: true });
        copyFileSync(program, app.exe, constants.COPYFILE_FICLONE);
        // Without its version stored upstream would first list the games as after an installation.
        app.store({ "lootnap:format": 1, "lootnap:upstreamVersion": upstreamVersion, "local:steamCheck": false, "local:indieGalaCheck": true });
        apps.add(app);
        return app;
    }

    #file = () => join(this.dir, "storage.json");

    stored() {
        return existsSync(this.#file()) ? JSON.parse(readFileSync(this.#file(), "utf8")) : {};
    }

    /** Only while no process of the app writes. One that runs reads the file again, and never half of it. */
    store(values) {
        writeFileSync(`${this.#file()}.new`, JSON.stringify({ ...this.stored(), ...values }));
        renameSync(`${this.#file()}.new`, this.#file());
    }

    /** Whose sign-ins it records. At its start the app with its icon forgets those of another (src/sessions.rs). */
    get sessionsOf() {
        if (process.platform === "darwin") return this.name;
        // The ending is that of a test copy (src/main.rs).
        return `${JSON.parse(readFileSync(join(import.meta.dirname, "..", "tauri.conf.json"), "utf8")).identifier}.test`;
    }

    environment() {
        const ways = wayIn.environment({ work: this.work, dir: this.dir, name: this.name, port: this.server.port, userPort: this.user.port });
        const { LOOTNAP_CONTAINER, ...elsewhere } = process.env;
        return { ...(this.isElsewhere ? { ...elsewhere, DISPLAY: this.display } : process.env), LOOTNAP_DATA_DIR: this.dir, ...ways };
    }

    /** Another copy, as on another computer: in the container an ordinary one, with a main window, an icon and a screen of its own. */
    async another() {
        const { exe, work, name, server } = this;
        const other = await App.make({ program: exe, work, number: `${name.split("-").at(-1)}-other`, server });
        other.isElsewhere = true;
        other.display = OTHER_DISPLAY;
        return other;
    }

    /** Any command, such as ["signin", "epic"]; none at all is the app with its icon. `storage`: only for the first process. */
    start(args, storage) {
        if (storage) this.store(storage);
        const run = new Run(this, args);
        this.#runs.push(run);
        return run;
    }

    /** Stops the claim run or whatever else is running, as a power cut would. */
    kill = () => this.#runs.at(-1).kill();

    /** One claim run up to its end; `then` is called once `when` says so. */
    async run({ args = [], storage, when, then } = {}) {
        const run = this.start(["claim", ...args], storage);
        const watch = when && setInterval(() => {
            const events = run.events();
            const claimed = events.filter(({ event, outcome }) => event === "attempt_ended" && outcome === "claimed").length;
            if (!when({ claimed, events })) return;
            clearInterval(watch);
            then();
        }, 50);
        try {
            return await run.result();
        } finally {
            clearInterval(watch);
        }
    }

    /** A picture of the screen as it is now, among the logs. Never on somebody's own computer. */
    async picture(path) {
        if (!process.env.CI) return;
        try {
            mkdirSync(dirname(path), { recursive: true });
            await wayIn.picture(path, this.display);
        } catch (error) {
            console.error(`no picture: ${error.message}`);
        }
    }

    /** For whoever wants to see how something looks to the user, whether the case passes or not. */
    async show(what) {
        // A page has its text a moment before the screen does.
        await new Promise((resolve) => setTimeout(resolve, 1000));
        await this.picture(join(import.meta.dirname, "..", "target", "fake-store-pictures", `${what.replaceAll(" ", "-")}.png`));
    }

    /** At the end of a case. Processes the app itself started end with it or are ended through the test user. */
    async stop() {
        this.stopNow();
        await Promise.allSettled(this.#runs.map(({ ended }) => ended));
    }

    stopNow() {
        for (const run of this.#runs) if (!run.isOver) run.kill();
        this.user.stop();
    }

    async remove() {
        this.forget();
        await remove(this.dir);
    }

    forget() {
        apps.delete(this);
        // Only ever a test copy's.
        if (this.name.startsWith(PREFIX)) wayIn.forget(this.name);
    }
}

/** For the end of the tests, however it comes. Their folders go with the one they are in. */
export function stopAll() {
    for (const app of apps) {
        app.stopNow();
        app.forget();
    }
}
