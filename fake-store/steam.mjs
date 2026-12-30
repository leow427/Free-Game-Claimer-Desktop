// Steam's store with made-up games, rebuilt after its real pages as they were on Dec 24 2026, signed out: the header, the
// search, a game's page and the form of a paid package. The free licence's form, the age check and what only a signed-in
// visitor sees follow upstream's scripts and tests.

import { setTimeout as wait } from "node:timers/promises";
import { image } from "./epic.mjs";
import { hash } from "./made-up.mjs";
import { signIn, signInForm } from "./sign-in.mjs";

const STORE = "https://store.steampowered.com";
const IMAGES = "shared.fastly.steamstatic.com";
const SESSION = hash("a Steam session").slice(0, 24);

const link = (game) => `${STORE}/app/${game.appId}/${game.title.replaceAll(" ", "_")}/`;
const picture = (game, name) => `https://${IMAGES}/store_item_assets/steam/apps/${game.appId}/${name}.jpg`;
const dollars = (cents) => `$${(cents / 100).toFixed(2)}`;
const redirect = (location) => ({ status: 302, headers: { Location: location }, html: "" });

function page(store, title, body) {
    const user = store.signedIn.has("steam")
        ? '<button class="pulldown global_action_link persona_name_text_content" id="account_pulldown">PlayerName1234</button>'
        : `<a class="global_action_link" href="${STORE}/login/">sign in</a>`;
    const config = JSON.stringify({ EUNIVERSE: 1, WEB_UNIVERSE: "public", LANGUAGE: "english", COUNTRY: "US" }).replaceAll('"', "&quot;");
    return { html: `<!DOCTYPE html><html class="responsive DesktopUI" lang="en"><head><meta charset="utf-8"><title>${title}</title></head><body class="v6">
<div id="global_header"><div id="global_actions"><div role="navigation" id="global_action_menu" aria-label="Account Menu">${user}</div></div></div>
<div class="responsive_page_template_content"><div id="application_config" style="display: none;" data-config="${config}"></div>${body}</div></body></html>` };
}

function discount(price, extraClass) {
    const percent = price ? 80 : 100;
    return `<div class="discount_block ${extraClass}" data-price-final="${price}" data-bundlediscount="0" data-discount="${percent}"><div class="discount_pct" aria-hidden="true">-${percent}%</div>
<div class="discount_prices" aria-hidden="true"><div class="discount_original_price">$29.99</div><div class="discount_final_price">${dollars(price)}</div></div></div>`;
}

const row = (game) => `<a href="${link(game)}?snr=1_7_7_2300_150_1" data-ds-appid="${game.appId}" data-ds-itemkey="App_${game.appId}" data-ds-tagids="[599,597]"
 class="search_result_row ds_collapse_flag" data-search-page="1"><div class="search_capsule"><img src="${picture(game, "capsule_231x87")}"></div>
<div class="responsive_search_name_combined"><div class="search_name ellipsis"><span class="title">${game.title}</span></div>
<div class="search_price_discount_combined responsive_secondrow" data-price-final="${game.listedPrice}">${discount(game.listedPrice, "search_discount_block")}</div></div></a>`;

const list = (store) => page(store, "Steam Search", `<div id="search_results" class="search_results"><div id="search_result_container">
<div id="search_resultsRows">${store.steamGames.map(row).join("")}</div></div></div>`);

/** A package on a game's page. A paid one's form fills the cart. */
function offer({ subId, title, price }) {
    const [path, label] = price ? ["cart/addtocart?redirect=1", "Add to Cart"] : ["freelicense/addfreelicense/", "Add to Account"];
    const fields = Object.entries({ snr: "1_5_9__403", originating_snr: "", action: "add_to_cart", sessionid: SESSION, subid: subId });
    return `<div class="game_area_purchase_game_wrapper"><div class="game_area_purchase_game" id="game_area_purchase_section_add_to_cart_${subId}">
<form name="add_to_cart_${subId}" action="${STORE}/${path}" method="POST">${fields.map(([name, value]) => `<input type="hidden" name="${name}" value="${value}">`).join("")}</form>
<h2 class="title">Buy ${title}</h2><div class="game_purchase_action"><div class="game_purchase_action_bg">${discount(price, "game_purchase_discount")}
<div class="btn_addtocart"><a role="button" class="btn_green_steamui btn_medium" href="javascript:addToCart(${subId});" id="btn_add_to_cart_${subId}"><span>${label}</span></a></div></div></div></div></div>`;
}

/** Another package is sold above the game's own, so that the first button on the page is never the right one. */
const product = (store, game) => page(store, `${game.title} on Steam`, `<div class="apphub_AppName">${game.title}</div>
<img class="game_header_image_full" src="${picture(game, "header")}"><div id="game_area_purchase" class="game_area_purchase">
${offer({ subId: game.subId + 1, title: `${game.title} Deluxe`, price: 599 })}${offer(game)}</div>
<script>function addToCart(id) { document.forms["add_to_cart_" + id].submit(); }</script>`);

/** Runs in the page. */
function ageScript({ appId, next }) {
    document.getElementById("view_product_page_btn").addEventListener("click", async (event) => {
        event.preventDefault();
        const [ageDay, ageMonth, ageYear] = ["ageDay", "ageMonth", "ageYear"].map((id) => document.getElementById(id).value);
        const answer = await fetch(`/agecheckset/app/${appId}/`, { method: "POST", body: new URLSearchParams({ ageDay, ageMonth, ageYear }) });
        if ((await answer.json()).success === 1) location.href = next;
    });
}

function ageCheck(store, game) {
    const select = (id, values) => `<select id="${id}">${values.map((value) => `<option value="${value}">${value}</option>`).join("")}</select>`;
    const count = (length, from) => Array.from({ length }, (_, index) => from + index);
    // The newest year is chosen at first, which is refused.
    return page(store, `${game.title} on Steam`, `<div id="app_agegate" class="agegate_ctn"><h2>Please enter your birth date to continue:</h2>
<div class="agegate_birthday_selector">${select("ageDay", count(31, 1))}${select("ageMonth", ["January", "February", "March"])}${select("ageYear", count(127, 1900).reverse())}</div>
<a class="btnv6_blue_hoverfade btn_medium" id="view_product_page_btn" href="#"><span>View Page</span></a></div>
<script>(${ageScript})(${JSON.stringify({ appId: game.appId, next: link(game) })})</script>`);
}

/**
 * `store`: { steamGames, signedIn: a Set of store ids, library: a Set of slugs, orders, isSteamRefusing (every page says 403) }. A game has title, slug, appId, subId,
 * price and listedPrice in cents (what its page and the search say), and may have hasAgeCheck, and failures: how many
 * requests for its licence fail before one works.
 */
export function steam(store) {
    let isAgeKnown = false;
    const byApp = (path) => store.steamGames.find(({ appId }) => path.match(/^\/(?:agecheck\/|agecheckset\/)?app\/(\d+)\//)?.[1] === String(appId));
    return {
        [IMAGES]: () => image,
        async "store.steampowered.com"({ method, url, body }) {
            const path = url.pathname;
            if (store.isSteamRefusing) return { status: 403, html: "<h1>Access Denied</h1>" };
            if (path === "/") return page(store, "Welcome to Steam", "<h1>Featured and recommended</h1>");
            if (path === "/search/") return list(store);
            // Like the real one it does not say whether the visitor is signed in.
            if (path === "/login/") {
                const form = signInForm({ path: "/login/send", next: "/", nameLabel: "Sign in with account name" });
                return { html: `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>Sign In</title></head><body>${form}</body></html>` };
            }
            if (path === "/login/send") return signIn(store, "steam", body);
            if (path === "/dynamicstore/userdata/") {
                const owned = store.steamGames.filter(({ slug }) => store.signedIn.has("steam") && store.library.has(slug));
                return { json: { rgWishlist: [], rgOwnedPackages: owned.map(({ subId }) => subId), rgOwnedApps: owned.map(({ appId }) => appId) } };
            }
            if (method === "POST" && path === "/freelicense/addfreelicense/") return addLicense(new URLSearchParams(body));
            if (method === "POST" && path === "/cart/addtocart") {
                store.orders.push(`cart: ${new URLSearchParams(body).get("subid")}`);
                return page(store, "Shopping Cart", "<h1>Your Shopping Cart</h1>");
            }
            const game = byApp(path);
            if (!game) return null;
            if (path.startsWith("/agecheckset/")) {
                await wait(400);
                isAgeKnown = method === "POST" && new Date().getFullYear() - Number(new URLSearchParams(body).get("ageYear")) > 18;
                return { json: { success: isAgeKnown ? 1 : 24 } };
            }
            const isAsked = game.hasAgeCheck && !isAgeKnown;
            if (path.startsWith("/agecheck/")) return isAsked ? ageCheck(store, game) : redirect(link(game));
            await wait(700);
            return isAsked ? redirect(`${STORE}/agecheck/app/${game.appId}/`) : product(store, game);
        },
    };

    async function addLicense(form) {
        const game = store.steamGames.find(({ subId }) => String(subId) === form.get("subid"));
        if (!game || game.price || form.get("sessionid") !== SESSION) return { status: 403, html: "" };
        await wait(1000);
        if (!store.signedIn.has("steam")) return redirect(`${STORE}/login/?redir=${encodeURIComponent(`app/${game.appId}/`)}`);
        if (game.failures > 0) {
            game.failures -= 1;
            return { status: 500, html: "" };
        }
        store.library.add(game.slug);
        store.orders.push(game.slug);
        return page(store, "Purchase", `<h1>${game.title} has been added to your account</h1>`);
    }
}
