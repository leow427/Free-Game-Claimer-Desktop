// The way in on macOS: a library loaded into the test copy. macOS lets no such library into a signed release.

import { execFile, execFileSync } from "node:child_process";
import { rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const here = import.meta.dirname;
const run = (program, ...args) => execFileSync(program, args, { stdio: "inherit" });

export const mac = {
    /** Made once, before the first case. */
    prepare(work) {
        const frameworks = ["AppKit", "Network", "Security", "WebKit"].flatMap((name) => ["-framework", name]);
        const sources = ["redirect.m", "user.m"].map((name) => join(here, name));
        const flags = ["-dynamiclib", "-fobjc-arc", "-Wall", "-Werror", "-mmacosx-version-min=14.0", ...frameworks];
        run("clang", ...flags, "-o", join(work, "redirect.dylib"), ...sources);
    },
    environment: ({ work, port, userPort }) => ({
        DYLD_INSERT_LIBRARIES: join(work, "redirect.dylib"),
        FAKE_STORE_PORT: String(port),
        FAKE_STORE_USER_PORT: String(userPort),
    }),
    /** A program that ignores the library says nothing of it. */
    isLoaded: (complaints) => complaints.includes("redirect: loaded"),
    /** Of the whole screen, so only ever on a machine nobody uses: see `picture` in app.mjs. */
    picture: (path) => promisify(execFile)("screencapture", ["-x", path]),
    /** WebKit keeps a program's pages under its name, also with a data folder of its own. */
    forget(name) {
        const folders = ["WebKit", "Caches", "HTTPStorages"].map((folder) => join(homedir(), "Library", folder, name));
        for (const path of [...folders, `${folders[2]}.binarycookies`]) rmSync(path, { recursive: true, force: true, maxRetries: 3 });
    },
};
