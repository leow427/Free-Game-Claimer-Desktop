// The panel of the container's page with a store's window in it (page/web-store.tsx): for a sign-in, a captcha, or whatever else a store
// wants from the user.
import { useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import { call } from "./host";
import { hide, shownWindow, useNews, type StoreWindow } from "./web-news";
import { StoreView } from "./web-store";

function Panel() {
    const news = useNews();
    const shown = shownWindow(news);
    const isOpen = shown !== null;
    // Kept while the panel slides away.
    const last = useRef<StoreWindow | undefined>(undefined);
    if (shown) last.current = shown.window;
    const window = last.current;

    useEffect(() => {
        if (!isOpen) return;
        const page = document.getElementById("root")!;
        const before = document.activeElement as HTMLElement | null;
        page.inert = true;
        return () => {
            page.inert = false;
            before?.focus();
        };
    }, [isOpen]);

    return (
        <>
            <div className={`web-shade${isOpen ? " is-open" : ""}`} onClick={() => hide(window)}/>
            <section className={`web-panel${isOpen ? " is-open" : ""}`} role="dialog" aria-label="The store's window" inert={!isOpen}>
                <StoreView window={window} isOpen={isOpen}>
                    <button type="button" className="btn btn-secondary" onClick={() => hide(window)}>Hide</button>
                    <button type="button" className="btn btn-secondary" disabled={!window} onClick={() => void call("closeWindow", { id: window!.id })}>
                        Close window
                    </button>
                </StoreView>
            </section>
        </>
    );
}

const place = document.createElement("div");
document.body.append(place);
createRoot(place).render(<Panel/>);
