// Fab with made-up assets. Its requests, their answers and the parts of an asset's page are those upstream's scripts and tests
// know (utils/fabPageRequest.ts, fabClaim.ts, fabCheckout.ts); its real pages were not seen. The checkout is Epic's, as in epic.mjs.

import { checkout, purchase } from "./epic.mjs";

const FREE_PAGE = "/limited-time-free";
/** It never comes, so the page never finishes loading (epic.mjs). */
const ENDLESS_IMAGE = '<img src="https://cdn1.epicgames.com/offer/fab/never.png" alt="">';

/** Runs in an asset's page. */
function listingScript({ uid }) {
    const buy = document.getElementById("buy");
    buy.addEventListener("click", () => {
        const frame = document.createElement("iframe");
        frame.src = `/payment/web/purchase?offers=${uid}`;
        frame.style = "position:fixed;inset:40px;width:90%;height:700px;border:0;background:#fff";
        document.body.append(frame);
        window.addEventListener("message", (event) => {
            if (event.origin !== location.origin || event.data !== "purchase-complete") return;
            frame.remove();
            window.postMessage({ message: { name: "epicPurchase.requestClose", reason: "WasSuccessful" } }, location.origin);
        });
    });
}

const page = (title, body) => `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>${title} | Fab</title></head><body><main>${body}</main></body></html>`;

const listing = (asset) => page(asset.title, `<h1>${asset.title}</h1><aside><div>Made-up Seller</div>
<button type="button" id="license-select" aria-haspopup="listbox" aria-expanded="false"><span class="fabkit-Eyebrow-root">Professional</span></button>
<button type="button" id="buy" class="fabkit-Button-root fabkit-Button--primary"><span>Buy now</span></button></aside>
<script>(${listingScript})(${JSON.stringify({ uid: asset.uid })})</script>`);

const DAY = 24 * 60 * 60_000;
const day = (days) => new Date(Date.now() + days * DAY).toISOString();

function details(asset) {
    const priceTier = { price: asset.isFree ? 0 : 19.99, discountedPrice: 0, discountStartDate: day(-1), discountEndDate: day(asset.endsInDays ?? 7) };
    return {
        uid: asset.uid, title: asset.title, user: { sellerName: "Made-up Seller" }, thumbnails: [],
        licenses: [{ slug: "professional", name: "Professional", offerId: asset.id, priceTier }],
    };
}

/** `store`: { fabAssets, signedIn: a Set of store ids, hasFabTerms: the account has accepted Fab's licence agreement, library, orders,
 * clicks }. An asset, apart from slug, title, uid and id, may have: isFree (Fab adds it without a checkout), price in cents (what
 * the checkout asks for it), captchaMs and saysThanks as in epic.mjs. `fabAdded`: the slugs Fab added without one.
 * `isFabRenewedByItsPage`: loading Fab's own page signs the user in again. `isFabChecking`: it shows only a security check.
 * `isFabEndless`: it never finishes loading. `fabLateMs`: so long after Epic sent the user back it knows them. */
export function fab(store) {
    const byUid = (uid) => store.fabAssets.find((asset) => asset.uid === uid);
    // Epic's checkout knows an asset by either of its ids.
    const ofOffer = (id) => store.fabAssets.find((asset) => id === asset.uid || id === asset.id);
    const redirect = (Location) => ({ status: 302, headers: { Location }, html: "" });
    return {
        async "www.fab.com"({ method, url, body }) {
            const { pathname } = url;
            if (pathname === "/i/blades/free_content_blade") return { json: { tiles: store.fabAssets.map((asset) => ({ listing: details(asset) })) } };
            if (pathname === "/login") return redirect(`https://www.epicgames.com/id/login?redirectUrl=${encodeURIComponent("https://www.fab.com/signed-in")}`);
            if (pathname === "/signed-in") {
                if (store.signedIn.has("epic")) setTimeout(() => store.signedIn.add("fab"), store.fabLateMs ?? 0);
                return redirect(FREE_PAGE);
            }
            if (pathname === FREE_PAGE && store.isFabRenewedByItsPage) store.signedIn.add("fab");
            if (pathname === FREE_PAGE && store.isFabChecking) return { html: page("Just a moment...", "<div id=\"challenge-running\"></div>").replace(" | Fab", "") };
            if (pathname === FREE_PAGE) return { html: page("Limited-Time Free", `<h1>Limited-Time Free</h1>${store.isFabEndless ? ENDLESS_IMAGE : ""}`) };
            if (pathname === "/payment/web/purchase") {
                const asset = ofOffer(url.searchParams.get("offers"));
                return asset && { html: checkout(asset) };
            }
            if (pathname.startsWith("/purchase/")) return purchase(store, ofOffer(JSON.parse(body).offer), pathname, body);
            const [, shown] = pathname.match(/^\/listings\/([0-9a-f-]{36})$/) ?? [];
            if (shown) return byUid(shown) && { html: listing(byUid(shown)) };
            const [, asked, isAdded] = pathname.match(/^\/i\/listings\/([0-9a-f-]{36})(\/add-to-library)?$/) ?? [];
            if (asked && !isAdded) return byUid(asked) && { json: details(byUid(asked)) };
            if (!store.signedIn.has("fab")) return { status: 401, json: { detail: "Authentication credentials were not provided." } };
            if (pathname === "/i/users/me/listings-states") {
                return { json: url.searchParams.getAll("listing_ids").map((uid) => ({ uid, acquired: store.library.has(byUid(uid)?.slug) })) };
            }
            if (pathname === "/i/users/me") return { json: { hasAcceptedBuyerTos: store.hasFabTerms ? "accepted" : "not_accepted" } };
            if (pathname === "/i/eula/fab_eula") return { json: { version: "3" } };
            if (pathname === "/i/eula/fab_eula/accept" && method === "POST") {
                store.hasFabTerms = true;
                return { json: {} };
            }
            if (!isAdded || method !== "POST") return null;
            const asset = byUid(asked);
            if (!asset.isFree || !store.hasFabTerms) return { status: 400, json: { detail: "Not free." } };
            store.library.add(asset.slug);
            store.fabAdded.push(asset.slug);
            return { json: {} };
        },
    };
}
