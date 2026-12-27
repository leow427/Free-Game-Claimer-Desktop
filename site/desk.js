// The small desktop at the top: its browser closes once by itself, which shows what keeps running. The button does it again.
const desk = document.getElementById("desk");
const toggle = document.getElementById("toggle");
const extensionState = document.getElementById("extension-state");
const appState = document.getElementById("app-state");

function setBrowser(isOpen) {
    desk.dataset.browser = isOpen ? "open" : "closed";
    extensionState.textContent = isOpen ? "Running" : "Stopped";
    appState.textContent = isOpen ? "Running" : "Still running";
    toggle.textContent = isOpen ? "Close the browser" : "Open the browser again";
}

let isUsed = false;

function byVisitor(isOpen) {
    isUsed = true;
    setBrowser(isOpen);
}

// A screen reader reads out what the visitor does here, not what plays by itself. It has to know before the click.
toggle.addEventListener("focus", () => document.querySelector(".states").setAttribute("aria-live", "polite"));
toggle.addEventListener("click", () => byVisitor(desk.dataset.browser === "closed"));
document.getElementById("close").addEventListener("click", () => byVisitor(false));
toggle.hidden = false;

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function play() {
    await wait(1600);
    if (isUsed) return;
    desk.dataset.browser = "aimed";
    // As long as the pointer takes in style.css.
    await wait(1150);
    if (!isUsed) setBrowser(false);
}

if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
    setBrowser(false);
} else {
    const seen = new IntersectionObserver(
        ([entry]) => {
            if (!entry.isIntersecting) return;
            seen.disconnect();
            play();
        },
        { threshold: 0.4 },
    );
    seen.observe(desk);
}
