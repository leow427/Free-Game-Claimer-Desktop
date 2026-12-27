// The container's desktop, over noVNC, which the base image serves (docs/container.md).

export type Screen = { paste(text: string): void; type(): void; close(): void };

// The page's own web server has it; the bundler is not to look for it.
const LIBRARY = "/core/rfb.js";
const KEYSYMS = "/core/input/keysymdef.js";
const RETRY_MS = 1_000;
const [BACKSPACE, TAB, ENTER, CONTROL, ALT, SUPER] = [0xff08, 0xff09, 0xff0d, 0xffe3, 0xffe9, 0xffeb];

export const hasTouch = matchMedia("(any-pointer: coarse)").matches;

/** `setLive`: whether the desktop can be seen. */
export function open(place: HTMLElement, setLive: (isLive: boolean) => void): Screen {
    let rfb: any = null;
    let keysyms: any = null;
    let isClosed = false;

    async function connect(): Promise<void> {
        try {
            const [{ default: RFB }, { default: known }] = await Promise.all([import(LIBRARY), import(KEYSYMS)]);
            if (isClosed) return;
            keysyms = known;
            rfb = new RFB(place, `${location.origin.replace(/^http/, "ws")}/websockify`, { shared: true, wsProtocols: ["binary"] });
        } catch {
            return again();
        }
        // The desktop takes the panel's size, so that the store lays its page out for it. The other is for a second browser's panel.
        rfb.resizeSession = true;
        rfb.scaleViewport = true;
        rfb.qualityLevel = 8;
        rfb.background = "transparent";
        rfb.addEventListener("connect", () => {
            setLive(true);
            rfb.focus();
        });
        rfb.addEventListener("disconnect", again);
    }

    function again(): void {
        rfb = null;
        if (isClosed) return;
        setLive(false);
        setTimeout(() => !isClosed && void connect(), RETRY_MS);
    }

    const press = (keysym: number) => rfb?.sendKey(keysym, null);

    function paste(text: string): void {
        if (!rfb || text === "") return;
        rfb.clipboardPasteFrom(text);
        // A Mac's Command is still down, which noVNC has told the desktop as one of these. With it Ctrl+V is another shortcut.
        rfb.sendKey(ALT, "MetaLeft", false);
        rfb.sendKey(SUPER, "MetaRight", false);
        rfb.sendKey(CONTROL, "ControlLeft", true);
        press("v".charCodeAt(0));
        rfb.sendKey(CONTROL, "ControlLeft", false);
        rfb.focus();
    }

    // noVNC keeps the keys for the desktop, and the browser then gives nobody what the user copied.
    const letPaste = (event: KeyboardEvent) => {
        if ((event.ctrlKey || event.metaKey) && !event.altKey && event.code === "KeyV") event.stopPropagation();
    };
    const onPaste = (event: ClipboardEvent) => {
        event.preventDefault();
        paste(event.clipboardData?.getData("text/plain") ?? "");
    };

    // A phone shows its keyboard only for a text field, and says what is typed only by what is in it then.
    const field = document.createElement("textarea");
    const EMPTY = "_".repeat(40);
    Object.assign(field, { className: "web-keys", autocapitalize: "off", autocomplete: "off", spellcheck: false, tabIndex: -1, value: EMPTY });
    field.setAttribute("autocorrect", "off");
    field.setAttribute("aria-hidden", "true");
    let typed = EMPTY;
    // Behind what is in it, which is there for the keyboard to delete.
    field.addEventListener("focus", () => field.setSelectionRange(field.value.length, field.value.length));
    field.addEventListener("input", (event) => {
        const now = field.value;
        let same = 0;
        while (same < typed.length && typed[same] === now[same]) same++;
        for (let n = same; n < typed.length; n++) press(BACKSPACE);
        for (const letter of now.slice(same)) press(letter === "\n" ? ENTER : keysyms.lookup(letter.codePointAt(0)));
        typed = now;
        // Not in the middle of a word, which the keyboard may still change.
        if (!(event as InputEvent).isComposing) field.value = typed = EMPTY;
    });
    field.addEventListener("keydown", (event) => {
        if (event.key !== "Tab") return;
        event.preventDefault();
        press(TAB);
    });

    place.append(field);
    place.addEventListener("keydown", letPaste, true);
    place.addEventListener("paste", onPaste);
    void connect();
    return {
        paste,
        type: () => field.focus(),
        close() {
            isClosed = true;
            rfb?.disconnect();
            field.remove();
            place.removeEventListener("keydown", letPaste, true);
            place.removeEventListener("paste", onPaste);
        },
    };
}
