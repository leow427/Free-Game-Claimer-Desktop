// What the menu of Lootnap's icon has on a desktop, for the container's page, which has no icon: how Lootnap is doing, what waits for the
// user and the stores. It stands where upstream's popup says which stores are signed out (scripts/bundle.mjs).
import { useState } from "react";
import { ManualClaimBtn } from "@/entrypoints/components/ManualClaimBtn.tsx";
import PendingRedemptions from "@/entrypoints/components/PendingRedemptions.tsx";
import { Platforms } from "@/entrypoints/enums/platforms.ts";
import { useStorageValue } from "@/entrypoints/hooks/useStorage.ts";
import { EPIC_SIGN_OUTS_KEY, keepsSigningOut } from "@/entrypoints/utils/epicSignOuts.ts";
import { t } from "@/entrypoints/utils/i18n.ts";
import { CARD_CLAIM_AT_KEY, isListOnly, isSignOutShown, LIST_ONLY_KEY } from "@/entrypoints/utils/listOnly.ts";
import { call } from "./host";
import { show, shownWindow, useNews, type News, type Store } from "./web-news";

const click = (id: string) => () => void call("click", { id });

type Listed = Store & { needsSignIn: boolean };

/** As upstream's notice: while games are only listed, only a claim from a game's card needs a sign-in. */
function useStores({ stores }: News): Listed[] {
    const isOnlyListing = isListOnly(useStorageValue<unknown>(LIST_ONLY_KEY));
    const claimedAt = useStorageValue<unknown>(CARD_CLAIM_AT_KEY);
    return stores.map((store) => {
        const isShown = isSignOutShown(isOnlyListing, claimedAt, store.name as Platforms, new Date());
        const isSaid = !store.isChecking && !store.isUnknown;
        return { ...store, needsSignIn: store.isOn && store.signedIn !== true && isSaid && !store.isSigningIn && isShown };
    });
}

const listed = (names: string[]): string => (names.length < 2 ? names.join() : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);

/** The one thing the user came to know, then what else there is to say. `status`: what this page has no button or list for. */
function describe({ isConnected, menu, windows }: News, stores: Listed[]): string[] {
    if (!isConnected) return ["No connection to your server", "This page tries again by itself."];
    if (!menu) return ["\u00a0"];
    if (menu.is_unreadable) return [menu.is_damaged ? "Lootnap's settings are damaged" : "Lootnap can't read its settings", ...menu.status];
    if (windows.some(({ needs_user }) => needs_user)) return ["A store's window needs you"];
    if (menu.is_claiming) return ["Checking the stores…"];
    if (menu.is_busy) return [menu.status[0]];
    const { waiting, codes, status } = menu;
    const [lastRun, nextCheck] = status;
    const signedOut = stores.filter(({ needsSignIn }) => needsSignIn).map(({ name }) => name);
    if (waiting.length > 0) return [waiting.length === 1 ? `${waiting[0][0]} waits for you` : `${waiting.length} games wait for you`, lastRun, nextCheck];
    if (menu.needs_link) return ["Amazon has to know your Epic account", lastRun, nextCheck];
    if (codes.length > 0) return [codes.length === 1 ? "A code waits for you" : "Codes wait for you", lastRun, nextCheck];
    if (signedOut.length > 0) return [`Sign in to ${listed(signedOut)}`, lastRun, nextCheck];
    if (menu.needs_user) return ["A store had a problem", "Settings shows which one.", lastRun, nextCheck];
    return [menu.automatic ? "Nothing needs you" : "Lootnap is paused", lastRun, nextCheck];
}

function State({ news, stores }: { news: News; stores: Listed[] }) {
    const { menu, windows } = news;
    const [headline, ...lines] = describe(news, stores);
    const isAsked = windows.some(({ needs_user }) => needs_user);
    const needsUser = menu?.needs_user || stores.some(({ needsSignIn }) => needsSignIn) || isAsked;
    // As upstream's note says it.
    const isEpicForgetful = keepsSigningOut(useStorageValue<unknown>(EPIC_SIGN_OUTS_KEY), new Date());
    const needsEpic = stores.some(({ name, needsSignIn }) => name === Platforms.Epic && needsSignIn);
    const isPutAway = (windows.length > 0 || news.isOpening) && !shownWindow(news);
    return (
        <section className={`web-state${needsUser ? " needs-user" : ""}`}>
            <h2 role="status">{headline}</h2>
            {lines.map((line) => <p key={line}>{line}</p>)}
            {needsEpic && isEpicForgetful && <p>{t("epicSignOutHint")}</p>}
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

const SIGNED_IN = "Signed in";

function stateOf({ isOn, signedIn, isSigningIn, isChecking, isUnknown, needsEpic }: Store): string {
    if (isSigningIn) return "Signing in…";
    if (needsEpic) return "Switch on Epic Games first";
    if (!isOn) return signedIn ? "Signed in, switched off" : "Switched off";
    if (isChecking) return "Checking…";
    if (isUnknown) return "No answer lately";
    return signedIn === null ? "Not signed in yet" : signedIn ? SIGNED_IN : "Signed out";
}

const classOf = (store: Listed): string =>
    store.needsSignIn ? "needs-user" : !store.isOn ? "is-off" : stateOf(store) === SIGNED_IN ? "is-signed-in" : "";

function Stores({ stores, isBusy }: { stores: Listed[]; isBusy: boolean }) {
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
                    <li key={store.id} className={classOf(store)}>
                        <span className="web-store-name">{store.name}</span>
                        <span className="web-store-state">{stateOf(store)}</span>
                        <button type="button" className="btn btn-secondary" disabled={isBusy || store.needsEpic} onClick={click(`signin-${store.id}`)}>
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
    const stores = useStores(news);
    return (
        <aside className="web-menu">
            <State news={news} stores={stores}/>
            <PendingRedemptions/>
            {stores.length > 0 && !news.menu?.is_unreadable && <Stores stores={stores} isBusy={news.menu?.is_busy ?? true}/>}
        </aside>
    );
}
