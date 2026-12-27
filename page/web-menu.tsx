// What the menu of Lootnap's icon has on a desktop, for the container's page, which has no icon: how Lootnap is doing, what waits for the
// user and the stores. It stands where upstream's popup says which stores are signed out (scripts/bundle.mjs).
import { useState } from "react";
import { ManualClaimBtn } from "@/entrypoints/components/ManualClaimBtn.tsx";
import PendingRedemptions from "@/entrypoints/components/PendingRedemptions.tsx";
import { call } from "./host";
import { show, shownWindow, useNews, type News, type Store } from "./web-news";

const click = (id: string) => () => void call("click", { id });

const needsSignIn = ({ isOn, signedIn, isSigningIn }: Store) => isOn && signedIn !== true && !isSigningIn;

const listed = (names: string[]): string => (names.length < 2 ? names.join() : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);

/** The one thing the user came to know, then what else there is to say. `status`: what this page has no button or list for. */
function describe({ isConnected, menu, stores, windows }: News): string[] {
    if (!isConnected) return ["No connection to your server", "This page tries again by itself."];
    if (!menu) return ["\u00a0"];
    if (menu.is_unreadable) return [menu.is_damaged ? "Lootnap's settings are damaged" : "Lootnap can't read its settings", ...menu.status];
    if (windows.some(({ needs_user }) => needs_user)) return ["A store's window needs you"];
    if (menu.is_claiming) return ["Checking the stores…"];
    if (menu.is_busy) return [menu.status[0]];
    const { waiting, codes, status } = menu;
    const [lastRun, nextCheck] = status;
    const signedOut = stores.filter(needsSignIn).map(({ name }) => name);
    if (waiting.length > 0) return [waiting.length === 1 ? `${waiting[0][0]} waits for you` : `${waiting.length} games wait for you`, lastRun, nextCheck];
    if (menu.needs_link) return ["Amazon has to know your Epic account", lastRun, nextCheck];
    if (codes.length > 0) return [codes.length === 1 ? "A code waits for you" : "Codes wait for you", lastRun, nextCheck];
    if (signedOut.length > 0) return [`Sign in to ${listed(signedOut)}`, lastRun, nextCheck];
    if (menu.needs_user) return ["A store had a problem", "Settings shows which one.", lastRun, nextCheck];
    return [menu.automatic ? "Nothing needs you" : "Lootnap is paused", lastRun, nextCheck];
}

function State({ news }: { news: News }) {
    const { menu, stores, windows } = news;
    const [headline, ...lines] = describe(news);
    const isAsked = windows.some(({ needs_user }) => needs_user);
    const needsUser = menu?.needs_user || stores.some(needsSignIn) || isAsked;
    const isPutAway = (windows.length > 0 || news.isOpening) && !shownWindow(news);
    return (
        <section className={`web-state${needsUser ? " needs-user" : ""}`}>
            <h2 role="status">{headline}</h2>
            {lines.map((line) => <p key={line}>{line}</p>)}
            <div className="web-actions">
                {isPutAway && (
                    <button type="button" className={`btn ${isAsked ? "btn-primary" : "btn-secondary"}`} onClick={show}>Show the store's window</button>
                )}
                {menu?.is_damaged && (
                    <button type="button" className="btn btn-primary" onClick={click("start-anew")}>Start over with empty settings</button>
                )}
                {menu?.waiting.map(([title, page]) => (
                    <button type="button" className="btn btn-primary" key={page} disabled={menu.is_busy} onClick={click(`claim-${page}`)}>
                        Claim {title}
                    </button>
                ))}
                {menu?.needs_link && (
                    <button type="button" className="btn btn-primary" disabled={menu.is_busy} onClick={click("link-epic")}>
                        Link your Epic account at Amazon
                    </button>
                )}
                {!menu?.is_unreadable && <ManualClaimBtn/>}
            </div>
        </section>
    );
}

function stateOf({ isOn, signedIn, isSigningIn }: Store): string {
    if (isSigningIn) return "Signing in…";
    if (!isOn) return signedIn ? "Signed in, switched off" : "Switched off";
    return signedIn === null ? "Not signed in yet" : signedIn ? "Signed in" : "Signed out";
}

function Stores({ stores, isBusy }: { stores: Store[]; isBusy: boolean }) {
    // Only a phone hides those that need nothing.
    const [isWhole, setWhole] = useState(false);
    return (
        <section className={`web-stores${isWhole ? " is-whole" : ""}`} aria-label="Stores">
            <h2>Stores</h2>
            <button type="button" className="link-button" aria-expanded={isWhole} onClick={() => setWhole(!isWhole)}>
                {isWhole ? "Show fewer" : "Show all"}
            </button>
            <ul>
                {stores.map((store) => (
                    <li key={store.id} className={needsSignIn(store) ? "needs-user" : store.isOn ? "" : "is-off"}>
                        <span className="web-store-name">{store.name}</span>
                        <span className="web-store-state">{stateOf(store)}</span>
                        <button type="button" className="btn btn-secondary" disabled={isBusy} onClick={click(`signin-${store.id}`)}>
                            {store.signedIn ? "Sign in again" : "Sign in"}
                        </button>
                        <button
                            type="button"
                            className="btn btn-secondary"
                            aria-label={`Open ${store.name}`}
                            disabled={isBusy}
                            onClick={click(`visit-${store.id}`)}
                        >
                            Open
                        </button>
                    </li>
                ))}
            </ul>
        </section>
    );
}

export default function Menu() {
    const news = useNews();
    return (
        <aside className="web-menu">
            <State news={news}/>
            <PendingRedemptions/>
            {news.stores.length > 0 && !news.menu?.is_unreadable && <Stores stores={news.stores} isBusy={news.menu?.is_busy ?? true}/>}
        </aside>
    );
}
