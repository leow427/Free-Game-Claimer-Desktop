// What became of a click, at the bottom of the window. Not a notification, which may be off or not allowed yet.
const SHOWN_MS = 8_000;

// There from the start: a screen reader tells only what changes in it.
const line = document.createElement("p");
line.className = "lootnap-notice";
line.setAttribute("role", "status");
document.body.append(line);
let timer: ReturnType<typeof setTimeout> | null = null;
let lasting = "";

// Called by Rust.
export function notice(text: string): void {
    line.textContent = text;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
        timer = null;
        line.textContent = lasting;
    }, SHOWN_MS);
}

// There whenever nothing else is, until it is called with another one, or with none.
export function stay(text: string): void {
    lasting = text;
    if (!timer) line.textContent = text;
}
