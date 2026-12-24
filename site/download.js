// Turns the links to GitHub's list of releases into downloads. Without an answer from GitHub, or a file for a
// system, they stay as they are.
const api = "https://api.github.com/repos/leow427/Free-Game-Claimer-Desktop/releases";
const endings = { mac: ".dmg", windows: "-setup.exe", linux: "_amd64.deb" };
const names = { mac: "Mac", windows: "Windows", linux: "Ubuntu" };

const button = document.getElementById("download");
const note = document.getElementById("note");

function visitorSystem() {
    const agent = navigator.userAgent;
    // An iPad says that it is a Mac.
    if (/Android|iPhone|iPad/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1)) return "phone";
    if (/Mac/.test(agent)) return "mac";
    if (/Windows/.test(agent)) return "windows";
    if (/Linux/.test(agent)) return "linux";
}

const system = visitorSystem();
if (names[system]) button.textContent = `Download for ${names[system]}`;

if (system === "phone") {
    note.textContent = "It only runs on a computer, so open this page on yours!";
    button.textContent = "See it on GitHub";
    button.href = "https://github.com/leow427/Free-Game-Claimer-Desktop";
    if (navigator.share) {
        button.textContent = "Send it to your computer";
        button.addEventListener("click", (event) => {
            event.preventDefault();
            // Rejects when the visitor closes the share sheet.
            navigator.share({ title: document.title, url: location.href }).catch(() => {});
        });
    }
}

async function linkDownloads() {
    const response = await fetch(api);
    if (!response.ok) return;
    // Not /releases/latest, which leaves out a beta marked as a pre-release. The newest comes first.
    const files = (await response.json()).flatMap((release) => release.assets);
    for (const [key, ending] of Object.entries(endings)) {
        const url = files.find((file) => file.name.endsWith(ending))?.browser_download_url;
        if (!url) continue;
        document.querySelector(`[data-file="${key}"]`).href = url;
        if (key === system) button.href = url;
    }
}

linkDownloads().catch(() => {});
