// The way in on Windows: the environment variables of WebView2 itself.

import { execFileSync } from "node:child_process";
import { join } from "node:path";

export const windows = {
    prepare() {},
    environment: ({ port, dir }) => ({
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--proxy-server=http://127.0.0.1:${port} --ignore-certificate-errors`,
        // FGCD's test copies share one, and WebView2 opens none twice with different arguments.
        WEBVIEW2_USER_DATA_FOLDER: join(dir, "webview"),
    }),
    isLoaded: () => true,
    picture(path) {
        execFileSync("powershell", ["-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.SystemInformation]::VirtualScreen
$image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$image.Save('${path}')`], { stdio: "inherit" });
    },
    forget() {},
};
