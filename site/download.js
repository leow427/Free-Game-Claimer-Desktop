// Turns the links to GitHub's list of releases into downloads. Without an answer from GitHub they stay as they are.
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

if (system === "phone") {
    note.textContent = "FGCD runs on a Mac or PC, so open this page there.";
    button.textContent = "See it on GitHub";
    button.href = "https://github.com/leow427/Free-Game-Claimer-Desktop";
    if (navigator.share) {
        button.textContent = "Send this page to your computer";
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
    const urls = {};
    for (const [key, ending] of Object.entries(endings)) {
        urls[key] = files.find((file) => file.name.endsWith(ending))?.browser_download_url;
        const link = document.querySelector(`[data-file="${key}"]`);
        if (urls[key]) link.href = urls[key];
        else link.replaceWith(Object.assign(document.createElement("span"), { className: "soon", textContent: "Not out yet" }));
    }
    if (system === "phone") return;
    if (urls[system]) {
        button.href = urls[system];
        button.textContent = `Download for ${names[system]}`;
    } else if (!Object.values(urls).some(Boolean)) {
        button.href = "https://github.com/leow427/Free-Game-Claimer-Desktop";
        button.textContent = "See it on GitHub";
        note.textContent = "The first beta is almost ready. The download will be right here.";
    }
}

linkDownloads().catch(() => {});
