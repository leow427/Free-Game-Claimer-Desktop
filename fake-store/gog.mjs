// GOG's store with one made-up giveaway, rebuilt after its real pages as they were on Dec 24 2026, signed out: the front page
// with the data its scripts start from, the menu, and the steps of the page for codes. No giveaway ran then, so its section
// and the answers to a claim follow upstream's tests.

import { setTimeout as wait } from "node:timers/promises";
import { image } from "./epic.mjs";
import { hash } from "./made-up.mjs";
import { ACCOUNT, signIn, signInForm } from "./sign-in.mjs";

const HOST = "https://www.gog.com";
const DAY = 24 * 60 * 60_000;
const LOGIN = `https://login.gog.com/auth?redirect_uri=${encodeURIComponent(`${HOST}/on_login_success?returnTo=/en`)}&response_type=code&layout=default-v2&brand=gog`;

/** GOG knows its products by number. */
const productId = (slug) => parseInt(hash(slug).slice(0, 7), 16);
const cover = (game) => `https://images.gog-statics.com/${hash(game.slug)}.png`;

/** Runs in every page: the menu shows neither of its two states until GOG has said who the visitor is. */
function menuScript() {
    fetch("/userData.json").then((answer) => answer.json()).then(({ isLoggedIn, username }) => {
        document.querySelector(".menu-account__user-name").textContent = username ?? "";
        document.querySelector(isLoggedIn ? ".js-menu-account" : ".js-menu-anonymous").hidden = false;
    });
}

// The real "Sign in" opens the form over the page. Here it is a page of its own, as GOG's sign-in address is.
const page = (title, main) => `<!DOCTYPE html><html lang="en" dir="ltr"><head><meta charset="utf-8"><title>${title}</title></head><body>
<nav class="menu"><div class="menu__container"><a class="menu__logo" href="/en">GOG</a>
<div class="menu-item has-submenu menu-anonymous js-menu-anonymous" hook-test="menuAnonymous" hidden><a class="menu-link menu-link--anonymous menu-uppercase" href="${LOGIN}" hook-test="menuAnonymousButton"><span>Sign in</span></a></div>
<div class="menu-item has-submenu menu-account js-menu-account" hidden><a class="menu-link menu-link--account" href="/en/account"><span class="menu-account__user-name"></span></a></div>
</div></nav>${main}<script>(${menuScript})()</script></body></html>`;

function storeState(giveaway) {
    const query = "?countryCode=US&locale=en-US&currencyCode=USD";
    const path = "sections.gog/v1/pages/2f";
    const [productsId, giveawayId] = ["products", "giveaway"].map(hash);
    const section = (sectionId, sectionType) => ({ sectionId, sectionType, isPersonalized: false, hideOnLoad: false, loadOnEmbed: true, contentSourceType: "static", visibilityControl: "ALL" });
    const entry = (id, properties) => ({ [`${path}/sections/${id}${query}`]: { status: 200, body: { properties, colors: [] } } });
    const sections = [section(productsId, "PRODUCTS_SECTION"), ...(giveaway ? [section(giveawayId, "GIVEAWAY_SECTION")] : [])];
    return {
        pageMetadata: {},
        [`${path}${query}`]: { status: 200, body: { config: { type: "landing_page", pageUrl: "/" }, sections } },
        ...entry(productsId, { products: [] }),
        ...(giveaway && entry(giveawayId, {
            endDate: new Date(Date.now() + 2 * DAY).toISOString(),
            product: { id: String(productId(giveaway.slug)), title: giveaway.title, slug: giveaway.slug, coverHorizontal: cover(giveaway) },
        })),
    };
}

const home = ({ giveaway }) => page("GOG.com", `<main>${giveaway ? `<giveaway><a href="/en/game/${giveaway.slug}"><img src="${cover(giveaway)}" alt=""></a>
<h2>${giveaway.title}</h2></giveaway>` : ""}</main>
<script id="gogcom-store-state" type="application/json">${JSON.stringify(storeState(giveaway))}</script>`);

const product = (game) => page(`${game.title} on GOG.com`, `<main class="layout"><h1 class="productcard-basics__title">${game.title}</h1>
<img class="productcard-player__logo" src="${cover(game)}" alt=""></main>`);

/** Runs in the page for codes. One button goes through all steps, and has no label while the page waits for GOG. */
function redeemScript({ isSignedIn }) {
    const app = document.getElementById("app");
    const input = document.getElementById("codeInput");
    const button = app.querySelector("button[type=submit]");
    let products = null;
    const setButton = (label) => {
        button.disabled = !label || (!products && input.value === "");
        button.innerHTML = label || '<span class="loading-indicator"></span>';
    };
    const ask = async (method) => {
        input.disabled = true;
        setButton("");
        const answer = await fetch(`https://redeem.gog.com/v1/bonusCodes/${input.value}`, { method });
        input.disabled = false;
        if (answer.ok) return (await answer.json()).products;
        app.querySelector(".error").textContent = "This code is not valid or was used before.";
        setButton("Continue");
        return null;
    };
    input.addEventListener("input", () => setButton("Continue"));
    app.querySelector("form").addEventListener("submit", async (event) => {
        event.preventDefault();
        if (!products) {
            products = await ask("GET");
            if (!products) return;
            input.hidden = true;
            app.querySelector(".product").textContent = products[0].title;
            setButton(isSignedIn ? "Redeem" : "Sign in");
        } else if (isSignedIn && await ask("POST")) {
            app.innerHTML = `<header><div class="success-message">Success</div></header><p>${products[0].title}</p><a href="/account">Go to library</a>`;
        }
    });
}

const redeemPage = (isSignedIn) => page("Redeem a code", `<main id="app"><form data-testid="redeemForm"><header>Redeem a code</header>
<input id="codeInput" class="input" type="text" placeholder="Enter your code"><p class="error"></p><p class="product"></p>
<footer><button type="submit" class="button" disabled>Continue</button></footer></form></main>
<script>(${redeemScript})(${JSON.stringify({ isSignedIn })})</script>`);

/** `store`: { giveaway: null or { title, slug }, offers: Prime Gaming's, whose codes for GOG are redeemed here, signedIn, library, orders,
 * isRedeemDead: the page for codes never answers, isBusy: the front page fails until somebody opens the site }. */
export function gog(store) {
    const isSignedIn = () => store.signedIn.has("gog");
    const add = ({ slug }) => {
        store.library.add(slug);
        store.orders.push(slug);
    };
    const redirect = (Location) => ({ status: 302, headers: { Location }, html: "" });
    const unauthorized = { status: 401, json: { message: "Unauthorized" } };
    return {
        "images.gog-statics.com": () => image,
        "login.gog.com": ({ url, body }) => {
            if (url.pathname === "/login_check") return signIn(store, "gog", body);
            if (url.pathname !== "/auth") return null;
            const form = signInForm({ path: "/login_check", next: url.searchParams.get("redirect_uri"), buttonLabel: "Log in now" });
            return { html: `<!DOCTYPE html><html><head><meta charset="utf-8"><title>Log in | GOG.com</title></head><body><h1>Log in</h1>${form}</body></html>` };
        },
        async "redeem.gog.com"({ method, url }) {
            const headers = { "Access-Control-Allow-Origin": HOST };
            const offer = store.offers.find(({ code }) => code && url.pathname === `/v1/bonusCodes/${code}`);
            // Not a second: upstream takes a button that is gone for that long for a redeemed code.
            await wait(500);
            if (!offer || store.library.has(offer.slug)) return { status: 404, headers, json: { reason: "code_not_found" } };
            if (method === "POST") {
                if (!isSignedIn()) return { ...unauthorized, headers };
                add(offer);
            }
            return { headers, json: { products: [{ id: productId(offer.slug), title: offer.title }] } };
        },
        async "www.gog.com"({ method, url }) {
            const { giveaway } = store;
            switch (url.pathname) {
                case "/":
                    store.isBusy = false;
                    return redirect(`${HOST}/en/`);
                case "/en":
                case "/en/": return store.isBusy ? { status: 503, html: "" } : { html: home(store) };
                case "/on_login_success": return redirect("/en");
                case "/en/redeem": return store.isRedeemDead ? new Promise(() => {}) : { html: redeemPage(isSignedIn()) };
                case "/userData.json": return { json: isSignedIn() ? { isLoggedIn: true, username: ACCOUNT.name } : { isLoggedIn: false } };
                case "/user/data/games": {
                    // Signed out it is a page that leads to the sign-in.
                    if (!isSignedIn()) return { html: '<!DOCTYPE html><meta http-equiv="refresh" content="0;url=\'/en##openlogin\'">' };
                    return { json: { owned: [...store.library].map(productId) } };
                }
                case "/giveaway/status":
                    if (!isSignedIn()) return unauthorized;
                    return giveaway ? { json: { isClaimed: store.library.has(giveaway.slug) } } : { status: 404, json: { message: "Not found" } };
                case "/giveaway/claim":
                    if (method !== "GET") return { status: 403, json: {} };
                    if (!isSignedIn()) return unauthorized;
                    if (!giveaway) return { status: 404, json: { message: "Not found" } };
                    if (store.library.has(giveaway.slug)) return { json: { message: "Giveaway already claimed" } };
                    add(giveaway);
                    await wait(800);
                    return { json: {} };
                default:
                    return giveaway && url.pathname === `/en/game/${giveaway.slug}` ? { html: product(giveaway) } : null;
            }
        },
    };
}
