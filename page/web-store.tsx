// A store's window, which is on the container's desktop, and what the user has to do there. What they click and type here goes to that
// window, and Lootnap sees none of it.
import { useEffect, useRef, useState } from "react";
import type { StoreWindow } from "./web-news";
import { hasTouch, open, type Screen } from "./web-screen";
import { notice } from "./window-notice";

/** Of a window's title (src/signin.rs, src/claim/store_pages.rs): the site, since there is no address bar, and what to do. */
function describe(window: StoreWindow | undefined): [site: string, what: string] {
    if (!window) return ["", "Opening the store…"];
    const own = "Lootnap";
    if (!window.needs_user) return [window.title.replace(`${own}: `, ""), "Lootnap is at work here. You don't have to do anything."];
    const [, site = "", what] = /^(\S+\.\S+) - (.*)$/.exec(window.title) ?? [];
    return [site, (what ?? window.title).replace(` (${own})`, "")];
}

async function paste(screen: Screen): Promise<void> {
    try {
        screen.paste(await navigator.clipboard.readText());
    } catch {
        notice("Lootnap may not read what you copied. Click into the store's window and paste with the keyboard.");
    }
}

/** `isOpen`: whether somebody looks at it. `children`: more buttons. */
export function StoreView({ window, isOpen, children }: { window: StoreWindow | undefined; isOpen: boolean; children?: any }) {
    const place = useRef<HTMLDivElement>(null);
    const [screen, setScreen] = useState<Screen | null>(null);
    const [isLive, setLive] = useState(false);
    const [site, what] = describe(window);

    useEffect(() => {
        if (!isOpen) return;
        const opened = open(place.current!, setLive);
        setScreen(opened);
        return () => {
            opened.close();
            setScreen(null);
            setLive(false);
        };
    }, [isOpen]);

    return (
        <>
            <header className="web-head">
                <p>
                    {site && <strong>{site}</strong>}
                    <span role="status">{what}</span>
                </p>
                <button type="button" className="btn btn-secondary" disabled={!isLive} onClick={() => void paste(screen!)}>Paste</button>
                {hasTouch && (
                    <button type="button" className="btn btn-secondary" disabled={!isLive} onClick={() => screen!.type()}>Keyboard</button>
                )}
                {children}
            </header>
            {hasTouch && <p className="web-hint">Scroll with two fingers.</p>}
            <div className={`web-screen${isLive && window ? " is-live" : ""}`} ref={place}/>
        </>
    );
}
