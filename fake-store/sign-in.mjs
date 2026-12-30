// The one made-up account, and the sign-in form all fake stores share. Their pages around it follow the real ones.

import { setTimeout as wait } from "node:timers/promises";

export const ACCOUNT = { email: "player@example.test", password: "Made-up-Pass-1234", name: "PlayerName1234" };

/** Runs in the page: sends the form, says what was wrong, shows the captcha if the store asks for one, and goes on. */
function script({ path, next }) {
    const form = document.getElementById("sign-in");
    const captcha = document.getElementById("sign-in-captcha");
    const send = async (isSolved) => {
        const { email, password } = Object.fromEntries(new FormData(form));
        const answer = await fetch(path, { method: "POST", body: JSON.stringify({ email, password, isSolved }) });
        const { problem, leadsTo } = await answer.json();
        document.getElementById("sign-in-problem").textContent = problem === "wrong" ? "Sorry, your email or password is wrong." : "";
        captcha.style = problem === "captcha" ? "width:400px;height:300px;border:0" : "width:0;height:0;border:0";
        if (leadsTo) location.href = leadsTo + location.search;
        else if (!problem) location.href = new URLSearchParams(location.search).get("redirectUrl") ?? next;
    };
    form.addEventListener("submit", (event) => { event.preventDefault(); send(false); });
    // A click before this would send the form the browser's own way.
    form.querySelector("button").disabled = false;
    window.addEventListener("message", ({ data }) => { if (data === "captcha-solved") send(true); });
}

/** `path`: where the form goes, see `signIn`. `next`: the page after it, unless the address names one as `redirectUrl`. */
export const signInForm = ({ path, next, nameLabel = "Email", buttonLabel = "Sign in" }) => `<form id="sign-in">
<label>${nameLabel}<input name="email" type="text"></label><label>Password<input name="password" type="password"></label>
<label><input name="remember" type="checkbox">Remember me</label><button type="submit" disabled>${buttonLabel}</button>
<p id="sign-in-problem" role="alert"></p></form>
<iframe id="sign-in-captcha" data-loading onload="delete this.dataset.loading" title="hCaptcha challenge" src="https://newassets.hcaptcha.com/captcha/v1/fake/static/hcaptcha.html" style="width:0;height:0;border:0"></iframe>
<script>(${script})(${JSON.stringify({ path, next })})</script>`;

/** The answer to it, for the store with that `id` in src/upstream.rs. A case adds the id to `store.captchaAt` for a captcha. */
export function signIn(store, id, body) {
    const { email, password, isSolved } = JSON.parse(body);
    if (store.captchaAt.has(id) && !isSolved) return { json: { problem: "captcha" } };
    if (email !== ACCOUNT.email || password !== ACCOUNT.password) return { json: { problem: "wrong" } };
    store.signedIn.add(id);
    return { json: { problem: null } };
}

/** The captcha's own page, in a frame. The test user cannot reach into it and asks it to click (hands.mjs). */
export const captchaSites = {
    // Slower than the form around it, as a real one is.
    "newassets.hcaptcha.com": () => wait(500, {
        html: `<!DOCTYPE html><title>hCaptcha</title><body style="font:20px sans-serif;text-align:center;background:#fff"><p>Made-up captcha</p>
<button type="button" style="font:inherit;padding:16px">I am human</button><script>
const button = document.querySelector("button");
button.addEventListener("click", () => parent.postMessage("captcha-solved", "*"));
window.addEventListener("message", ({ data }) => { if (data === "click") button.click(); });</script>`,
    }),
};
