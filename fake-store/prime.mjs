// Prime Gaming on Amazon Luna's pages, with made-up offers. The empty page, the redirects and what a claim does were read from
// Luna's own page and scripts on Dec 24 2026, signed out; the names of the elements and Luna's answers follow upstream's scripts
// and tests. An Epic account that is not linked opens a popup, as in the owner's claims (docs/plan.md).

import { setTimeout as wait } from "node:timers/promises";
import { image } from "./epic.mjs";
import { hash } from "./made-up.mjs";
import { ACCOUNT, signIn, signInForm } from "./sign-in.mjs";

const LUNA = "https://luna.amazon.com";
const DAY = 24 * 60 * 60_000;
const CSRF = "bWFkZS11cCB0b2tlbg+/bWFkZS11cA==";

const picture = (offer) => `https://m.media-amazon.com/images/I/${hash(offer.id).slice(0, 11)}.jpg`;
const pathOf = (offer) => `/claims/${offer.slug}/dp/${offer.id}`;

/** Runs in the page, which is empty until this draws it: first who the visitor is, then the rest. */
function lunaScript({ userName, hasPrime, offers, offer }) {
    const root = document.getElementById("root");
    const token = document.querySelector("[name=csrf-key]").value;
    const button = (target, label) => `<button type="button" data-a-target="${target}"><div class="${target}"><p>${label}</p></div></button>`;
    root.innerHTML = '<nav data-a-target="top-nav"></nav><main data-a-target="prime-main"></main>';
    const [nav, main] = root.children;

    const showDetails = (code) => {
        main.innerHTML = code
            ? `<h1>Success, you received a code to redeem ${offer.title}.</h1><input type="text" readonly value="${code}"><button type="button">Copy code</button>`
            : `<h1>Success, you claimed ${offer.title}.</h1>`;
    };
    const claim = async ({ currentTarget }) => {
        if (offer.needsLink) {
            const back = encodeURIComponent(`${location.origin}/claims/oauth/redirect/epic`);
            window.open(`https://www.epicgames.com/id/authorize?client_id=made-up&response_type=code&redirect_uri=${back}`, "_blank", "width=600,height=800");
            return;
        }
        currentTarget.setAttribute("data-state", "loading");
        const answer = await fetch("/graphql", {
            method: "POST",
            headers: { "content-type": "application/json", "csrf-token": token },
            body: JSON.stringify({ operationName: "placeOrders", variables: { itemId: offer.id } }),
        });
        const { data: { placeOrders: order } } = await answer.json();
        if (order.error) return;
        history.pushState({}, "", `${location.pathname}/details${location.search}`);
        showDetails(order.claimCode);
    };
    const showOffer = () => {
        if (location.pathname.endsWith("/details") && offer.isClaimed) return showDetails(offer.code);
        main.innerHTML = `<img src="${offer.picture}" alt=""><h1>${offer.title}</h1>${button("buy-box_call-to-action", offer.isClaimed ? "Collected" : "Get game")}`;
        const get = main.querySelector("button");
        get.disabled = offer.isClaimed;
        get.addEventListener("click", claim);
    };
    const showOffers = () => {
        main.innerHTML = `<button type="button" data-type="Game">Games</button><div data-a-target="offer-list-FGWP_FULL">${offers.map((one) => `
<div class="item-card__action"><a data-a-target="FGWPOffer" href="${one.path}?ingress=amzn"><img class="tw-image" src="${one.picture}" alt=""></a>
<div class="item-card-details__body__primary">${one.title}</div>${one.isClaimed ? "<p>Collected</p>" : ""}</div>`).join("")}</div>`;
    };

    setTimeout(() => {
        nav.innerHTML = (hasPrime ? "" : button("try-prime-button", "Try Prime"))
            + (userName ? `<button type="button" data-a-target="amazon-user-dropdown"><p data-a-target="user-dropdown-first-name-text">${userName}</p></button>` : button("sign-in-button", "Sign in"));
        nav.querySelector('[data-a-target="sign-in-button"]')?.addEventListener("click", ({ currentTarget }) => {
            currentTarget.disabled = true;
            location.href = `https://gaming.amazon.com/prime/signin/us?returnTo=${encodeURIComponent(location.href)}`;
        });
    }, 600);
    setTimeout(offer ? showOffer : showOffers, 900);
}

const amazonPage = (title, head, body) => `<!DOCTYPE html><html dir="ltr"><head><meta charset="utf-8"><title>${title}</title>${head}</head><body>${body}</body></html>`;

function lunaPage(store, offer) {
    const isSignedIn = store.signedIn.has("prime");
    // The code is in no page before its offer is claimed.
    const told = (one) => one && {
        title: one.title, id: one.id, path: pathOf(one), picture: picture(one), isClaimed: isSignedIn && one.isClaimed === true,
        needsLink: one.slug.endsWith("-epic") && !store.isEpicLinked, ...(isSignedIn && one.isClaimed && { code: one.code }),
    };
    const state = {
        userName: isSignedIn ? ACCOUNT.name : null, hasPrime: isSignedIn && !store.hasNoPrime, offers: store.offers.map(told), offer: told(offer),
    };
    return amazonPage("Amazon Luna", `<input type='hidden' name='csrf-key' value='${CSRF}' />`,
        `<div id="root"></div><script>(${lunaScript})(${JSON.stringify(state)})</script>`);
}

function listed(store, offer) {
    const isSignedIn = store.signedIn.has("prime");
    const isClaimed = offer.isClaimed === true;
    const missingRequiredAccountLink = offer.slug.endsWith("-epic") && !store.isEpicLinked;
    const eligibility = isSignedIn ? { offerState: "LIVE", isClaimed, canClaim: !isClaimed && !store.hasNoPrime, missingRequiredAccountLink } : null;
    return {
        id: offer.id, isFGWP: true, isDirectEntitlement: false,
        assets: {
            title: offer.title,
            externalClaimLink: `https://gaming.amazon.com/${offer.slug}/dp/${offer.id}?ref_=SM_FGWP`,
            cardMedia: { defaultMedia: { src1x: picture(offer) } },
        },
        offers: [{ id: hash(offer.id), endTime: new Date(Date.now() + 20 * DAY).toISOString(), offerSelfConnection: { eligibility } }],
    };
}

/**
 * `store`: { offers, isEpicLinked, hasNoPrime, signedIn, library, orders }. An offer: { title, slug, id, code }, where the slug's end
 * names the shop; `code` is only for shops that want one, and the game is the user's once it is redeemed there. `isClaimed` is set here.
 */
export function prime(store) {
    const isSignedIn = () => store.signedIn.has("prime");
    const redirect = (Location) => ({ status: 302, headers: { Location }, html: "" });
    return {
        "m.media-amazon.com": () => image,
        "gaming.amazon.com": ({ url }) => {
            if (url.pathname === "/home") return redirect(`${LUNA}/claims/home?g=s`);
            if (!url.pathname.startsWith("/prime/signin/")) return null;
            return redirect(`https://www.amazon.com/ap/signin?openid.return_to=${encodeURIComponent(url.searchParams.get("returnTo"))}`);
        },
        "www.amazon.com": ({ url, body }) => {
            if (url.pathname === "/ap/signin/send") return signIn(store, "prime", body);
            if (url.pathname !== "/ap/signin") return null;
            const form = signInForm({ path: "/ap/signin/send", next: url.searchParams.get("openid.return_to"), nameLabel: "Email or mobile phone number" });
            return { html: amazonPage("Amazon Sign-In", "", `<h1>Sign in</h1>${form}`) };
        },
        async "luna.amazon.com"({ method, url, headers, body }) {
            if (url.pathname === "/claims/home") return { html: lunaPage(store) };
            if (url.pathname === "/graphql") {
                // Luna refuses other sites, and a token that is not from its own page.
                if (method !== "POST" || headers.origin !== LUNA || headers["csrf-token"] !== CSRF) return { status: 403, json: {} };
                return graphql(JSON.parse(body));
            }
            const offer = store.offers.find((offer) => [pathOf(offer), `${pathOf(offer)}/details`].includes(url.pathname));
            return offer ? { html: lunaPage(store, offer) } : null;
        },
    };

    async function graphql({ operationName, variables }) {
        if (operationName !== "placeOrders") {
            const [isMember, items] = [isSignedIn() && !store.hasNoPrime, store.offers.map((offer) => listed(store, offer))];
            return { json: { data: { currentUser: { isSignedIn: isSignedIn(), isAmazonPrime: isMember, isTwitchPrime: isMember }, games: { items } } } };
        }
        const offer = store.offers.find(({ id }) => id === variables.itemId);
        const isLinked = store.isEpicLinked || !offer.slug.endsWith("-epic");
        if (!isSignedIn() || store.hasNoPrime || offer.isClaimed || !isLinked) return { json: { data: { placeOrders: { error: { code: "UNKNOWN" } } } } };
        offer.isClaimed = true;
        if (!offer.code) {
            store.library.add(offer.slug);
            store.orders.push(offer.slug);
        }
        await wait(2000);
        return { json: { data: { placeOrders: { orderState: "SUCCEEDED", claimCode: offer.code } } } };
    }
}
