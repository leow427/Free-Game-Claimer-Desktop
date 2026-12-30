// The way in on Linux: a library loaded into the test copy, and a message bus of its own for its notifications. It needs
// gcc, WebKitGTK's development files and dbus-daemon, which a build of Lootnap needs as well, and a desktop or xvfb-run.

import { execFile, execFileSync } from "node:child_process";
import { chmodSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { promisify } from "node:util";

const run = (program, ...args) => execFileSync(program, args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
/** By the copy's name: its message bus, { address, pid }. */
const buses = new Map();

function busOf(name) {
    if (!buses.has(name)) {
        // With the numbers: Ubuntu 24.04's newest version takes the next option for one otherwise.
        const [address, pid] = run("dbus-daemon", "--session", "--fork", "--print-address=1", "--print-pid=1").trim().split("\n");
        buses.set(name, { address, pid: Number(pid) });
    }
    return buses.get(name);
}

export const linux = {
    prepare(work) {
        const flags = run("pkg-config", "--cflags", "--libs", "webkit2gtk-4.1").trim().split(/\s+/);
        const sources = ["redirect-linux.c", "user-linux.c"].map((name) => join(import.meta.dirname, name));
        run("gcc", "-shared", "-fPIC", "-Wall", "-Werror", "-o", join(work, "redirect.so"), ...sources, ...flags, "-lX11", "-ldl");
        // A page for the browser goes to the test user.
        const open = join(work, "xdg-open");
        writeFileSync(open, '#!/bin/bash\nprintf \'{"opened":"%s"}\\n\' "$1" > "/dev/tcp/127.0.0.1/$FAKE_STORE_USER_PORT"\n');
        chmodSync(open, 0o755);
    },
    environment: ({ work, dir, name, port, userPort }) => ({
        LD_PRELOAD: join(work, "redirect.so"),
        FAKE_STORE_PORT: String(port),
        FAKE_STORE_USER_PORT: String(userPort),
        DBUS_SESSION_BUS_ADDRESS: busOf(name).address,
        PATH: `${work}:${process.env.PATH}`,
        // Test copies would share their pages' data, and find the settings of whoever runs them.
        XDG_DATA_HOME: join(dir, "share"),
        XDG_CONFIG_HOME: join(dir, "config"),
        XDG_CACHE_HOME: join(dir, "cache"),
        GDK_BACKEND: "x11",
    }),
    isLoaded: (complaints) => complaints.includes("redirect: loaded"),
    picture: (path, display) => promisify(execFile)("import", ["-display", display, "-window", "root", path]),
    forget(name) {
        const bus = buses.get(name);
        buses.delete(name);
        if (bus) process.kill(bus.pid);
    },
};
