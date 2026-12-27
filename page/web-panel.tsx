// The panel of the container's page with a store's window in it, which is on the container's desktop: for a sign-in, a captcha, or
// whatever else a store wants from the user. What they click and type here goes to that window, and FGCD sees none of it.
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { call } from "./host";
import { hide, shownWindow, useNews, type StoreWindow } from "./web-news";
import { hasTouch, open, type Screen } from "./web-screen";
import { notice } from "./window-notice";

/** Of a window's title (src/signin.rs, src/claim/store_pages.rs): the site, since there is no address bar, and what to do. */
function describe(window: StoreWindow | undefined): [site: string, what: string] {
    if (!window) return ["", "Opening the store…"];
    const own = "Free Game Claimer Desktop";
    if (!window.needs_user) return [window.title.replace(`${own}: `, ""), "FGCD is at work here. You don't have to do anything."];
    const [, site = "", what] = /^(\S+\.\S+) - (.*)$/.exec(window.title) ?? [];
    return [site, (what ?? window.title).replace(` (${own})`, "")];
}

async function paste(screen: Screen): Promise<void> {
    try {
        screen.paste(await navigator.clipboard.readText());
    } catch {
        notice("Your browser doesn't let this page read what you copied. Click into the store's window and paste with the keyboard.");
    }
}

function Panel() {
    const news = useNews();
    const shown = shownWindow(news);
    const isOpen = shown !== null;
    const place = useRef<HTMLDivElement>(null);
    const [screen, setScreen] = useState<Screen | null>(null);
    const [isLive, setLive] = useState(false);
    // Kept while the panel slides away.
    const last = useRef<StoreWindow | undefined>(undefined);
    if (shown) last.current = shown.window;
    const window = last.current;
    const [site, what] = describe(window);

    useEffect(() => {
        if (!isOpen) return;
        const page = document.getElementById("root")!;
        const before = document.activeElement as HTMLElement | null;
        page.inert = true;
        const opened = open(place.current!, setLive);
        setScreen(opened);
        return () => {
            opened.close();
            setScreen(null);
            setLive(false);
            page.inert = false;
            before?.focus();
        };
    }, [isOpen]);

    return (
        <>
            <div className={`web-shade${isOpen ? " is-open" : ""}`} onClick={() => hide(window)}/>
            <section className={`web-panel${isOpen ? " is-open" : ""}`} role="dialog" aria-label="The store's window" inert={!isOpen}>
                <header>
                    <p>
                        {site && <strong>{site}</strong>}
                        <span role="status">{what}</span>
                    </p>
                    <button type="button" className="btn btn-secondary" disabled={!isLive} onClick={() => void paste(screen!)}>Paste</button>
                    {hasTouch && (
                        <button type="button" className="btn btn-secondary" disabled={!isLive} onClick={() => screen!.type()}>Keyboard</button>
                    )}
                    <button type="button" className="btn btn-secondary" onClick={() => hide(window)}>Hide</button>
                    <button type="button" className="btn btn-secondary" disabled={!window} onClick={() => void call("closeWindow", { id: window!.id })}>
                        Close window
                    </button>
                </header>
                {hasTouch && <p className="web-hint">Scroll with two fingers.</p>}
                <div className={`web-screen${isLive && window ? " is-live" : ""}`} ref={place}/>
            </section>
        </>
    );
}

const place = document.createElement("div");
document.body.append(place);
createRoot(place).render(<Panel/>);
