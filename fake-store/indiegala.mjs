// IndieGala's freebies pages, rebuilt after the real ones as they were on Dec 24 2026 (signed out), with made-up games.
// The answers to "add to library" are those upstream's script knows (utils/indieGalaGiveaway.ts).

import { createHash } from "node:crypto";
import { setTimeout as wait } from "node:timers/promises";
import { image } from "./epic.mjs";
import { signIn, signInForm } from "./sign-in.mjs";

const HOST = "freebies.indiegala.com";
const cover = (game) => `https://www.indiegalacdn.com/imgs/devs/freebies/products/${game.uuid}/prodmain/1761983673.png`;
const token = (game) => createHash("sha256").update(game.slug).digest("hex");

function header(store) {
    const user = store.signedIn.has("indiegala")
        ? '<a class="tcf-general-rc tcf-secondary-buttons-fc" href="https://www.indiegala.com/library">Library</a>'
        : '<div class="header-top-notlogged"><a class="tcf-general-rc tcf-secondary-buttons-fc tcf-secondary-buttons-b" href="#" target="_blank">Login</a></div>';
    return `<header class="default-header contents-wrapper"><div class="header-top tcf-general-sc">
<nav class="left header-top-backlink-cont hide-under-1175"><ul></ul></nav><div class="right header-top-user">${user}</div><div class="clear"></div></div></header>`;
}

const page = (title, body) => `<!DOCTYPE html><html><head><meta charset="utf-8"><title>${title}</title></head><body class="body">${body}</body></html>`;

const picture = (game) => `<img class="display-none async-img-load" alt="${game.title}" data-img-src="${cover(game)}" src="${cover(game)}">`;

const list = (store) => page("Free PC Games", `<div class="developer-page"><div class="page-container relative">${header(store)}
<section class="main-container"><div class="contents-wrapper"><div class="row products-row">${store.freebies.map((game) => `
<div class="col-3 products-col"><div class="products-col-inner box-shadow-1 relative"><a class="fit-click" href="https://${HOST}/${game.slug}"></a>
<figure class="product-img">${picture(game)}</figure><figcaption class="overflow-auto product-title-cont">
<div class="left product-title">${game.title}</div><div class="right product-get-btn">GET</div></figcaption></div></div>`).join("")}
</div></div></section></div></div>`);

const product = (store, game) => page(`${game.title} - galaFreebies`, `<input name="csrfmiddlewaretoken" type="hidden" value="${token(game)}">
<div class="developer-product-page relative tcf-general-fc"><div class="page-container relative tcf-general-cb">${header(store)}
<section class="main-container"><div class="contents-wrapper"><figure class="left developer-product-main-img display-none">${picture(game)}</figure>
<figcaption><h1 class="developer-product-title tcf-main-title-fc">${game.title}</h1></figcaption>
<div class="section-title developer-product-contents-title" id="download-section">Download</div>
<div class="developer-product-download"><div class="developer-product-download-button-cont"></div></div></div></section></div></div>`);

/** The main site: the same menu for everyone, which its script swaps once signed in. It has no wheel to spin. */
const home = (store, body) => page("IndieGala", `<ul id="main-menu-user"><li class="not-logged"><a href="/login">Login</a></li></ul>${body}
<script>if (${store.signedIn.has("indiegala")}) document.querySelector("#main-menu-user").innerHTML = '<li class="logged"><a href="/library">Library</a></li>';</script>`);

/** `store`: { freebies: [{ slug, title, uuid, claimMs }], signedIn: a Set of store ids, library: a Set of slugs, orders }. `claimMs`: how long
 * the store takes to add it, which may be Infinity. `freebiesRefused`: how many requests for the list it refuses at first; `freebiesBusy`: how many
 * it is too busy to answer, before those. */
export function indieGala(store) {
    return {
        "www.indiegalacdn.com": () => image,
        "www.indiegala.com": ({ url, body }) => {
            if (url.pathname === "/login/send") return signIn(store, "indiegala", body);
            if (url.pathname === "/login") return { html: home(store, signInForm({ path: "/login/send", next: "/", buttonLabel: "Login" })) };
            return url.pathname === "/" ? { html: home(store, "<h1>Game bundles</h1>") } : null;
        },
        async [HOST]({ method, url, headers }) {
            if (url.pathname === "/") {
                if (store.freebiesBusy > 0) {
                    store.freebiesBusy -= 1;
                    return { status: 503, html: "Service Unavailable" };
                }
                if (!(store.freebiesRefused > 0)) return { html: list(store) };
                store.freebiesRefused -= 1;
                return { status: 403, html: "Forbidden" };
            }
            const [, uuid, slug] = url.pathname.match(/^\/developers\/ajax\/add-to-library\/([0-9a-f-]{36})\/([^/]+)\/freebies$/) ?? [];
            const game = store.freebies.find((game) => game.slug === (slug ?? url.pathname.slice(1)));
            if (!game) return null;
            if (!slug) return { html: product(store, game) };
            if (method !== "POST" || uuid !== game.uuid || headers["x-csrftoken"] !== token(game)) return { status: 403, json: {} };
            await (game.claimMs === Infinity ? new Promise(() => {}) : wait(game.claimMs ?? 0));
            if (!store.signedIn.has("indiegala")) return { json: { status: "login" } };
            if (store.library.has(slug)) return { json: { status: "added" } };
            store.library.add(slug);
            store.orders.push(slug);
            return { json: { status: "ok" } };
        },
    };
}
