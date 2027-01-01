// Epic's store with made-up games, rebuilt after its real pages: the list of free games, the product page, their headers
// and the sign-in page as they were on Dec 24 2026, signed out. The checkout is the page upstream captured during a real
// claim. What only a signed-in visitor sees (the "Loading" button, the dialogs) follows upstream's scripts and tests.

import { randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { setTimeout as wait } from "node:timers/promises";
import { signIn, signInForm } from "./sign-in.mjs";

const STORE = "https://store.epicgames.com";
const CAPTURED = new URL(
    "../upstream/wxt-dev-wxt/entrypoints/tests/fixtures/epic-checkout/ar-usd-weekly-free-security-check-free.html", import.meta.url);
const CAPTURED_GAME = "Skull and Bones Deluxe Edition";

const PIXEL = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==", "base64");
export const image = { status: 200, headers: { "Content-Type": "image/png" }, html: PIXEL };

/** Runs in the page: what Epic's own scripts do around the buy button. */
function productScript(game) {
    const button = document.querySelector('button[class*="_sidebarBuyButton_"]');
    const label = (text) => { button.firstElementChild.textContent = text; };
    const dialog = (html) => {
        const box = document.createElement("div");
        box.innerHTML = `<div role="dialog" aria-modal="true" data-state="open" class="_content_1mw2p_12"
            style="position:fixed;inset:40px;overflow:auto;background:#fff;border:1px solid">${html}</div>`;
        document.body.append(box);
        return box;
    };
    const openCheckout = () => {
        const box = dialog('<div id="webPurchaseContainer" style="width:100%;height:700px"></div>');
        const frame = document.createElement("iframe");
        frame.src = `/purchase?highlightColor=0078f2&offers=1-${game.namespace}-${game.id}&showNavigation=true#/purchase/payment-methods`;
        frame.style = "width:100%;height:100%;border:0";
        box.querySelector("#webPurchaseContainer").append(frame);
        window.addEventListener("message", (event) => {
            if (event.origin !== location.origin || event.data !== "purchase-complete") return;
            box.remove();
            label("In Library");
            dialog('<h2 id="launcher-onboard-install-prompt-title">Get the launcher to play</h2><button type="button">Download</button>');
        });
    };
    button.addEventListener("click", () => {
        if (button.textContent !== "Get") return;
        label("Loading");
        if (game.isSessionOld) return setTimeout(() => { location.href = `/login?state=${encodeURIComponent(location.pathname)}`; }, 400);
        if (!game.isWindowsOnly) return setTimeout(openCheckout, 400);
        const box = dialog('<h2>Device not supported</h2><p>This product is not compatible with your current device.</p>'
            + '<button type="button">Cancel</button><button type="button"><span>Continue</span></button>');
        box.querySelector("button:last-of-type").addEventListener("click", () => { box.remove(); openCheckout(); });
    });
    const gate = document.querySelector('[data-testid="content-gate"]');
    gate?.querySelector("button").addEventListener("click", () => gate.parentElement.remove());
    // Signed in, the page asks what the account owns before the button says anything.
    if (button.textContent === "Loading") {
        fetch(`/api/owned/${game.slug}`).then((answer) => answer.json()).then(({ isOwned }) => label(isOwned ? "In Library" : "Get"));
    }
}

/** Runs in the checkout's frame. */
function checkoutScript(offer) {
    const app = document.getElementById("purchase-app");
    const post = (path, body) => fetch(path, { method: "POST", body: JSON.stringify(body) }).then((answer) => answer.json());
    // Before the page's own handlers: which button was clicked, for the test's report.
    document.addEventListener("click", (event) => {
        const button = event.target.closest?.("button");
        if (button) navigator.sendBeacon("/purchase/clicked", JSON.stringify({ offer, label: button.textContent.trim() }));
    }, true);
    const showPriced = () => {
        app.replaceChildren(document.getElementById("priced").content.cloneNode(true));
        const button = Array.from(app.querySelectorAll("button")).find((button) => button.textContent.trim() !== "");
        button.addEventListener("click", async () => {
            button.disabled = true;
            const { isConfirmed, saysThanks } = await post("/purchase/confirm", { offer });
            if (!isConfirmed) return;
            if (saysThanks) app.innerHTML = "<h1>Thanks for your order!</h1><p>Order number: A0000000000000</p>";
            else parent.postMessage("purchase-complete", location.origin);
        });
    };
    const challenge = document.getElementById("talon_container_checkout_free_prod");
    post("/purchase/preview", { offer }).then(({ captchaMs }) => {
        if (!captchaMs) return showPriced();
        challenge.classList.add("is-shown");
        const end = () => {
            if (challenge.style.visibility === "hidden") return;
            // A challenge that is over keeps its size and is hidden.
            challenge.style.visibility = "hidden";
            showPriced();
        };
        setTimeout(end, captchaMs);
        window.addEventListener("message", ({ data }) => { if (data === "captcha-solved") end(); });
    });
}

const inline = (script, value) => `<script>(${script})(${JSON.stringify(value)})</script>`;

function navigation(store, path) {
    const state = encodeURIComponent(path);
    const isSignedIn = store.signedIn.has("epic");
    // The real one says it once its script has run.
    const late = (isSignedIn) => setTimeout(() => document.querySelector("egs-navigation").setAttribute("isloggedin", isSignedIn), LATE);
    const said = store.headerMs ? "" : `isloggedin="${isSignedIn}"`;
    const script = store.headerMs ? `<script>(${String(late).replace("LATE", store.headerMs)})("${isSignedIn}")</script>` : "";
    return `<nav class="_topNav_mrobj_25"><egs-navigation disablesearch="true" dir="ltr" domain="${STORE}" ${said}
        locale="en-US" signinlinkhref="/login?state=${state}&amp;lang=en-US" signoutlinkhref="/logout?state=${state}&amp;lang=en-US"
        sticky="false" walletbalancehref="https://accounts.epicgames.com/account/payments?productName=egs&amp;lang=en-US"></egs-navigation></nav>${script}`;
}

function page(store, path, title, main) {
    return `<!DOCTYPE html><html lang="en-US" dir="ltr" data-egs-surface="web" class="epic-wf"><head><meta charset="utf-8">
<title>${title} | Epic Games Store</title></head><body class="eds_370_m0fvud0 isDesktopUa">
<div class="_component_r79cq_1"></div>${navigation(store, path)}
<div id="app-main-content" class="_mainView_18f70_7 egs-ui-browser">${main}</div>
<div role="region" aria-label="Notifications (F8)" tabindex="-1"></div>
<script type="application/json">{"messages":{"epic.purchase.done":"Thanks for your order","epic.purchase.action.buy_now":"Buy Now"}}</script>
<iframe height="1" width="1" style="display:none;visibility:hidden"></iframe>
<div id="onetrust-consent-sdk" data-nosnippet="true"><div role="dialog" aria-modal="true" aria-label="Privacy Preference Center" style="display:none">
<button type="button">Allow All</button></div></div></body></html>`;
}

const buttonClass = "eds_370_3ezmi30 eds_370_3ezmi32 eds_370_g1avra2 eds_370_g1avra0 eds_370_19s876i0 eds_370_g1avra9 eds_370_3ezmi37";

/** Over the page, as upstream's test has it. The real one wants a date of birth before its button works. */
const gate = ({ title }) => `<div class="_takeover_1q1t6_27" style="position:fixed;inset:0;background:#fff"><section data-testid="content-gate" role="dialog" aria-label="${title}">
<h5>${title}</h5><span>Enter your date of birth to continue</span><a href="/">Back to Store</a><button type="button">Continue</button></section></div>`;

function product(store, game) {
    const label = store.signedIn.has("epic") ? "Loading" : "Get";
    return `<div class="_pageLayout_pkny4_7"><main id="main-focus" tabindex="-1" class="_layout_1gvtf_25">
<h1>${game.title}</h1><div class="_mainWithSidebar_1gvtf_61"><div class="_sidebar_1gvtf_36"><section class="_sidebar_i0oc6_7">
<div class="_sidebarLogo_1em0b_10 _logoAndWide_1em0b_24" data-testid="picture"><picture><img src="https://cdn1.epicgames.com/offer/${game.id}/logo.png" alt=""></picture></div>
<section aria-label="Content advisory ratings"><span class="eds_370_cbt6nt0">PEGI 3</span></section>
<div class="_tags_jr2mw_1"><span class="eds_370_19um2dp20">Base Game</span></div>
<div class="eds_370_127iqd00"><div role="group" aria-label="Free, was $19.99, -100%."><div aria-hidden="true"><span>-100%</span><span>*<s>$19.99</s></span><span>Free</span></div>
<div><p aria-hidden="true">Sale ends soon</p></div></div>
<div class="eds_370_127iqd00"><button type="button" tabindex="0" class="${buttonClass} eds_370_1uj6frh0 eds_370_2n4e7b0 _sidebarBuyButton_i0oc6_33"><span class="eds_370_3ezmi3f">${label}</span></button>
<button type="button" tabindex="0" aria-label="Add to Cart" data-state="closed" data-tooltip-trigger="true" class="${buttonClass}"></button></div>
<button type="button" tabindex="0" aria-label="Wishlist, ${game.title}" aria-pressed="false" class="${buttonClass}"><span class="eds_370_3ezmi3f">Wishlist</span></button></div>
<div><span>Developer</span><span>Made-up Studio</span></div></section></div></div>
${game.hangingImage ? `<img src="https://cdn1.epicgames.com/offer/${game.id}/never.png" alt="">` : ""}</main></div>
${game.hasGate ? gate(game) : ""}
${inline(productScript, { slug: game.slug, id: game.id, namespace: game.namespace, isWindowsOnly: game.isWindowsOnly, isSessionOld: store.isSessionOld })}`;
}

/** The captured page without Epic's scripts and styles, which its hosts would have to answer for. */
function captured(game) {
    const text = readFileSync(CAPTURED, "utf8");
    if (!text.includes(CAPTURED_GAME)) throw new Error("upstream's captured checkout has changed: see fake-store/epic.mjs");
    const own = text.replace(/<!-- Captured live.*?-->/s, "").replace(/<script\b.*?<\/script>|<style\b.*?<\/style>|<link\b[^>]*>/gs, "");
    return own.replaceAll(CAPTURED_GAME, game.title).replace(/https:\/\/cdn1\.epicgames\.com\/offer\/[^"]+/, `https://cdn1.epicgames.com/offer/${game.id}/portrait.png`);
}

const paid = (game) => `<div id="purchase-app-root"><h6>Checkout</h6><div class="purchase-avatar"><span aria-hidden="true">P</span><p>PlayerName1234</p></div>
<div><span>${game.title}</span></div><div><div><span>Price</span><span>$19.99</span></div><div><span>Total</span><span>$${(game.price / 100).toFixed(2)}</span></div></div>
<button type="button"><span class="eds-button__label">Place Order</span></button></div>`;

/** The checkout's own page, for the frame it comes in. */
export function checkout(game) {
    const [, before, app, after] = captured(game).match(/^(.*<div id="purchase-app">)(.*)(<\/div><input type="hidden" id="paymentWebBase".*)$/s);
    // The order's button says "Pay Now" until Epic's pricing answers.
    const unpriced = '<div id="purchase-app-root"><h6>Checkout</h6><button type="button" disabled=""><span class="eds-button__label">Pay Now</span></button></div>';
    const style = `<style>#h_captcha_checkbox_checkout_free_prod iframe { width: 0; height: 0; border: 0 }
#talon_container_checkout_free_prod { position: fixed; inset: 0; overflow: auto; background: #121212; color: #fff; text-align: center }
#talon_container_checkout_free_prod:not(.is-shown), .talon_error_container { display: none }
.talon_close_button { position: absolute; top: 16px; right: 16px }
.talon_logo { height: 48px; margin-top: 16px }
#talon_container_checkout_free_prod iframe { width: 400px; height: 300px }</style>`;
    return before.replace("</head>", `${style}</head>`) + unpriced + after.replace("</body>",
        `<template id="priced">${game.price ? paid(game) : app}</template>${inline(checkoutScript, game.id)}</body>`);
}

/** Where Epic asks for the code it has sent. Path and field are what other projects know of the real page, which was not seen. */
const CODE_PATH = "/id/login/mfa";
/** The same at a page that Lootnap does not know, for `isCodePageUnknown`. */
const OTHER_CODE_PATH = "/id/login/made-up";
const codePath = (store) => (store.isCodePageUnknown ? OTHER_CODE_PATH : CODE_PATH);

const codePage = (field) => `<!DOCTYPE html><html lang="en-US"><head><meta charset="utf-8"><title>Two-factor sign in | Epic Games</title></head><body>
<h1>Enter the code we sent you</h1><form id="code"><label>Security code<input name="${field}" type="text"></label><button type="submit">Continue</button></form>
<script>document.getElementById("code").addEventListener("submit", async (event) => {
    event.preventDefault();
    const answer = await fetch("/id/api/code", { method: "POST", body: event.target.elements["${field}"].value });
    if ((await answer.json()).isRight) location.href = new URLSearchParams(location.search).get("redirectUrl");
});</script></body></html>`;

/**
 * With `store.sessionMs` the cookies alone say who is signed in, as at the real Epic (docs/plan.md, "Who sees Epic's "Remember me""): EPIC_SSO for that
 * long, there 8 hours, and two from which the sign-in page brings that one back: EPIC_SESSION_AP and EPIC_SSO_RM. They have no end date.
 */
function sessionCookies(store) {
    if (!store.sessionMs) return {};
    const short = `Max-Age=${store.sessionMs / 1000}; Expires=${new Date(Date.now() + store.sessionMs).toUTCString()}; `;
    return { "Set-Cookie": [`EPIC_SSO=${madeUp()}; ${short}Path=/; ${EPICS_COOKIE}`, `EPIC_SSO_RM=${madeUp()}; Path=/; ${EPICS_COOKIE}`, `EPIC_SESSION_AP=${madeUp()}; Path=/id; ${EPICS_COOKIE}`] };
}

const EPICS_COOKIE = "Domain=.epicgames.com; HttpOnly; Secure; SameSite=None";
const madeUp = () => randomBytes(600).toString("hex");
const hasCookie = (headers, name) => (headers.cookie ?? "").split("; ").some((cookie) => cookie.startsWith(`${name}=`));

/** Before each answer of Epic's, for a store with `sessionMs`. */
function recognize(store, headers) {
    if (!store.sessionMs) return;
    store.signedIn[hasCookie(headers, "EPIC_SSO") ? "add" : "delete"]("epic");
    store.isRenewable = hasCookie(headers, "EPIC_SESSION_AP") && hasCookie(headers, "EPIC_SSO_RM");
}

function sendCode(store) {
    store.codesSent = (store.codesSent ?? 0) + 1;
}

function signInWithPassword(store, body) {
    const answer = signIn(store, "epic", body);
    if (answer.json.problem) return answer;
    if (!store.wantsCode) return { ...answer, headers: sessionCookies(store) };
    store.signedIn.delete("epic");
    sendCode(store);
    return { json: { problem: null, leadsTo: codePath(store) } };
}

/**
 * "Sign in with Google": a popup that goes to Google and comes back to Epic, which tells the page that opened it and closes. The
 * button's id and its address are the real page's, as of Dec 29 2026. Whether that asks its server before it opens the popup is not known.
 */
const openGoogle = "window.open('/id/login/google/forward', 'sandbox', 'width=400,height=600')";
const googleButton = (store) => `<button type="button" id="login-with-google"
    onclick="${store.googleAsksMs ? `fetch('/id/api/google').then(() => ${openGoogle})` : openGoogle}">Sign in with Google</button>
<script>window.addEventListener("message", ({ origin, data }) => {
    if (origin !== location.origin) return;
    if (data === "signed-in") location.href = new URLSearchParams(location.search).get("redirectUrl");
    if (data === "code") location.href = "${codePath(store)}" + location.search;
    if (data === "unknown") document.getElementById("sign-in-problem").textContent = "There is no Epic Games account for that Google account.";
});</script>`;

const GOOGLE_CALLBACK = "https://www.epicgames.com/id/login/google/callback?code=made-up";

const googlePage = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>Sign in - Google Accounts</title></head><body><h1>Choose an account</h1>
<button type="button" onclick="location.href = '${GOOGLE_CALLBACK}'">Made-up account</button></body></html>`;

const googleCallback = (word) => `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>Epic Games</title></head><body>
<script>window.opener.postMessage("${word}", location.origin); window.close();</script></body></html>`;

function signInPage(store) {
    const renew = `setTimeout(() => fetch("/id/api/renew", { method: "POST" }).then((answer) => answer.json())
        .then(({ isRenewed }) => { if (isRenewed) location.href = new URLSearchParams(location.search).get("redirectUrl"); }), 1500)`;
    return `<!DOCTYPE html><html lang="en-US"><head><meta charset="utf-8"><title>Sign in to Your Epic Games account | Epic Games</title></head><body>
<div id="root"><h1>Sign in to Epic Games</h1>${signInForm({ path: "/id/api/login", nameLabel: "Email Address", buttonLabel: "Continue" })}${googleButton(store)}</div>
<iframe height="1" width="1" style="display:none;visibility:hidden"></iframe>
<div role="presentation" class="MuiDialog-root MuiModal-root" style="visibility:hidden"><h1>One more step</h1>
<h4>Please complete a security check to continue</h4><button type="button">TRY AGAIN</button></div>
<script>${renew}</script></body></html>`;
}

const DAY = 24 * 60 * 60_000;
const take = (ms, game) => wait(ms * (game.slowness ?? 1));

function listed(game) {
    const isAnnounced = game.startsInDays > 0;
    const [start, end] = [game.startsInDays ?? -1, game.endsInDays ?? (game.startsInDays ?? -1) + 7].map((days) => new Date(Date.now() + days * DAY).toISOString());
    const images = ["OfferImageTall", "OfferImageWide", "DieselStoreFrontWide"];
    // This week's "mystery game" had a slug of its product only.
    const mappings = game.hasNoMapping ? [] : [{ pageSlug: game.slug, pageType: "productHome" }];
    const price = isAnnounced ? 1999 : 0;
    const fmtPrice = { originalPrice: "$19.99", discountPrice: isAnnounced ? "$19.99" : "0", intermediatePrice: isAnnounced ? "$19.99" : "0" };
    const offers = [{ promotionalOffers: [{ startDate: start, endDate: end, discountSetting: { discountType: "PERCENTAGE", discountPercentage: 0 } }] }];
    return {
        title: game.title, id: game.id, namespace: game.namespace, description: game.title, effectiveDate: start,
        offerType: game.hasNoMapping ? "OTHERS" : "BASE_GAME", expiryDate: null, viewableDate: start, status: "ACTIVE",
        isCodeRedemptionOnly: false,
        keyImages: images.map((type) => ({ type, url: `https://cdn1.epicgames.com/offer/${game.id}/${type}.png` })),
        seller: { id: game.namespace, name: "Made-up Publisher" }, productSlug: game.hasNoMapping ? game.slug : null,
        urlSlug: game.id, url: null, items: [{ id: game.id, namespace: game.namespace }], customAttributes: [],
        categories: [{ path: "freegames" }, { path: "games/edition/base" }], tags: [], catalogNs: { mappings }, offerMappings: mappings,
        price: {
            totalPrice: { discountPrice: price, originalPrice: 1999, voucherDiscount: 0, discount: 1999 - price, currencyCode: "USD", currencyInfo: { decimals: 2 }, fmtPrice },
            lineOffers: [{ appliedRules: isAnnounced ? [] : [{ id: game.id, endDate: end, discountSetting: { discountType: "PERCENTAGE" } }] }],
        },
        promotions: { promotionalOffers: isAnnounced ? [] : offers, upcomingPromotionalOffers: isAnnounced ? offers : [] },
    };
}

const list = (elements) => ({ json: { data: { Catalog: { searchStore: { elements, paging: { count: 40, total: elements.length } } } } } });

/**
 * `store`: { games, signedIn: a Set of store ids, isRenewable, isKnownToGoogle (it asks
 * nothing), isGoogleStranger (Epic has no account for Google's), wantsCode (after the right password or Google, Epic sends a code, counted in
 * codesSent, and signs the user in only once one was typed on a page of its own), isCodePageUnknown (that page is one that Lootnap does not know), sessionMs (see `sessionCookies`), googleAsksMs (the button asks Epic for so long before it opens Google's popup), headerMs (after that the header says who is there), isSessionOld ("Get" leads to the sign-in page, though the header still
 * shows an account), library: a Set of slugs, orders and clicks: what happened }. A game, apart from slug, title, id and namespace,
 * may have: price in cents, captchaMs (it goes away by itself then, or once solved), isWindowsOnly, saysThanks, hasNoMapping,
 * hasGate (only a person gets past it), isDead (its page never answers), startsInDays (announced, not free yet), endsInDays, hangingImage and slowness, how many times
 * longer than usual the store takes.
 */
export function epic(store) {
    const headers = { "x-egs-edge-ip-country": "US", "x-egs-edge-session": store.signedIn.has("epic") ? "user" : "anon", Vary: "Cookie" };
    const byOffer = (id) => store.games.find((game) => id?.includes(game.id));
    return {
        "store-site-backend-static-ipv4.ak.epicgames.com": ({ url }) => (url.pathname === "/freeGamesPromotions" ? list(store.games.map(listed)) : null),
        "cdn1.epicgames.com": ({ url }) => (url.pathname.endsWith("/never.png") ? new Promise(() => {}) : image),
        "www.epicgames.com": ({ url, headers: asked, body }) => {
            recognize(store, asked);
            if (url.pathname === "/id/login") return { html: signInPage(store) };
            if (url.pathname === "/id/api/login") return signInWithPassword(store, body);
            if (url.pathname === CODE_PATH) return { html: codePage("code-input-0") };
            if (url.pathname === OTHER_CODE_PATH) return { html: codePage("made-up") };
            if (url.pathname === "/id/api/code") {
                if (body) store.signedIn.add("epic");
                return { headers: body ? sessionCookies(store) : {}, json: { isRight: Boolean(body) } };
            }
            if (url.pathname === "/id/api/google") return wait(store.googleAsksMs, { json: {} });
            if (url.pathname === "/id/login/google/forward") return { status: 302, headers: { Location: "https://accounts.google.com/" }, html: "" };
            if (url.pathname === "/id/login/google/callback") {
                if (store.isGoogleStranger) return { html: googleCallback("unknown") };
                if (store.wantsCode) {
                    sendCode(store);
                    return { html: googleCallback("code") };
                }
                store.signedIn.add("epic");
                store.isSessionOld = false;
                return { html: googleCallback("signed-in") };
            }
            if (url.pathname !== "/id/api/renew") return null;
            if (store.isRenewable) {
                store.signedIn.add("epic");
                store.isSessionOld = false;
            }
            return { headers: store.isRenewable ? sessionCookies(store) : {}, json: { isRenewed: store.signedIn.has("epic") && !store.isSessionOld } };
        },
        "accounts.google.com": () => (store.isKnownToGoogle ? { status: 302, headers: { Location: GOOGLE_CALLBACK }, html: "" } : { html: googlePage }),
        async "store.epicgames.com"({ method, url, headers: asked, body }) {
            recognize(store, asked);
            const path = url.pathname.replace(/^\/en-US(?=\/|$)/, "");
            if (method === "HEAD" || path === "" || path === "/") return { headers, html: page(store, "/", "Download and play PC games", "<main></main>") };
            if (path === "/login") {
                const back = encodeURIComponent(STORE + (url.searchParams.get("state") ?? "/"));
                return { status: 302, headers: { Location: `https://www.epicgames.com/id/login?redirectUrl=${back}` }, html: "" };
            }
            if (path === "/graphql") return list([]);
            if (path.startsWith("/api/owned/")) {
                const game = store.games.find((game) => path === `/api/owned/${game.slug}`);
                await take(1200, game);
                return { json: { isOwned: store.library.has(game.slug) } };
            }
            if (path === "/purchase") {
                const game = byOffer(url.searchParams.get("offers"));
                return game && { headers, html: checkout(game) };
            }
            if (path.startsWith("/purchase/")) return purchase(store, byOffer(JSON.parse(body).offer), path, body);
            const game = store.games.find((game) => path === `/p/${game.slug}`);
            if (!game) return null;
            // The server moves the language from the path to the query.
            if (path !== url.pathname) return { status: 307, headers: { Location: `${path}?lang=en-US` }, html: "" };
            if (game.isDead) return new Promise(() => {});
            await take(1000, game);
            return { headers, html: page(store, `${path}?lang=en-US`, game.title, product(store, game)) };
        },
    };
}

/** What the checkout's page asks of its server for `game`. Fab has the same checkout. */
export async function purchase(store, game, path, body) {
    if (path === "/purchase/clicked") {
        store.clicks.push({ slug: game.slug, label: JSON.parse(body).label });
        return { json: {} };
    }
    if (path === "/purchase/preview") {
        await take(3500, game);
        return { json: { captchaMs: game.captchaMs } };
    }
    // As with the real store the order is made before the page hears of it.
    store.orders.push(game.slug);
    if (!game.price) store.library.add(game.slug);
    await take(4000, game);
    return { json: { isConfirmed: true, saysThanks: game.saysThanks === true } };
}
