// How a test copy of FGCD reaches the fake store and trusts it, and how the test user (user.mjs) gets into it. All of it
// comes from outside and holds for the test's own processes only. Nothing on the computer is changed.

import { execFileSync } from "node:child_process";
import { rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const here = import.meta.dirname;
const run = (program, ...args) => execFileSync(program, args, { stdio: "inherit" });

const mac = {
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
    picture: (path) => run("screencapture", "-x", path),
    /** WebKit keeps a program's pages under its name, also with a data folder of its own. */
    forget(name) {
        const folders = ["WebKit", "Caches", "HTTPStorages"].map((folder) => join(homedir(), "Library", folder, name));
        for (const path of [...folders, `${folders[2]}.binarycookies`]) rmSync(path, { recursive: true, force: true, maxRetries: 3 });
    },
};

const windows = {
    prepare() {},
    environment: ({ port, dir }) => ({
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--proxy-server=http://127.0.0.1:${port} --ignore-certificate-errors`,
        // FGCD's test copies share one, and WebView2 opens none twice with different arguments.
        WEBVIEW2_USER_DATA_FOLDER: join(dir, "webview"),
    }),
    isLoaded: () => true,
    picture(path) {
        run("powershell", "-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.SystemInformation]::VirtualScreen
$image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$image.Save('${path}')`);
    },
    forget() {},
};

export const wayIn = { darwin: mac, win32: windows }[process.platform];
