// Reads the store window's state for lootnap's attempt log. Evaluated from Rust every second; returns a
// JSON string. Selectors and labels are upstream's, under upstream/wxt-dev-wxt/entrypoints/.
// Only structure and Epic's own labels are read: no query strings, names or cookies leave the page.
(() => {
    const normalize = (text) => (text || "").replace(/\s+/g, " ").trim().toLowerCase();
    const labels = (list) => new Set(list.map(normalize));

    // utils/epicLabels.ts, BUILT_IN_EPIC_LABELS.owned
    const OWNED = labels([
        "In Library", "في المكتبة", "In der Bibliothek", "In Bibliothek", "En la biblioteca", "En biblioteca",
        "Dans la bibliothèque", "Nella libreria", "ライブラリに所有", "라이브러리에 있음", "W bibliotece", "Na Biblioteca",
        "В библиотеке", "ในไลบรารี", "Kütüphanede", "已在库中", "在收藏庫中",
    ]);
    // utils/epicLabels.ts, BUILT_IN_EPIC_LABELS.freeOrder
    const FREE_ORDER = labels([
        "Add to Library", "أضف إلى المكتبة", "Zur Bibliothek hinzufügen", "Añadir a la biblioteca", "Agregar a la biblioteca",
        "Ajouter à la bibliothèque", "Aggiungi alla libreria", "ライブラリに追加", "라이브러리에 추가", "Dodaj do biblioteki",
        "Adicionar à Biblioteca", "Добавить в библиотеку", "เพิ่มไปยังไลบรารี", "Kütüphaneye Ekle", "添加到库", "新增至收藏庫",
    ]);
    // utils/epicLabels.ts, BUILT_IN_EPIC_LABELS.paidOrder and PAID_ORDER_PATTERN
    const PAID_ORDER = labels(["place order", "place your order", "complete order", "pay now", "purchase", "complete purchase", "confirm purchase"]);
    const PAID_ORDER_PATTERN = /^(?:place (?:your )?order|complete order|pay(?: now| .*\d)?|(?:complete |confirm )?purchase)$/;
    // utils/epicLabels.ts, BUILT_IN_EPIC_LABELS.done
    const DONE = ["thanks for your order", "it's all yours", "it’s all yours", "has been added to your library"];
    // utils/helpers.ts, EPIC_BUY_BUTTON_SELECTOR
    const BUY_BUTTON = '[data-testid="purchase-cta-button"], button[class*="_sidebarBuyButton_"]';
    // utils/epicPageState.ts, SECURITY_CHECK_SELECTOR and SECURITY_CHECK_TITLE
    const SECURITY_CHECK = ".cf_challenge_container, #challenge-form, #challenge-running";
    const SECURITY_CHECK_TITLE = /^just a moment/i;
    // utils/epicOrderTotal.ts, CHECKOUT_PATH
    const CHECKOUT_PATH = /^\/(?:[a-z]{2}(?:-[A-Za-z]{2,4})?\/)?(?:checkout|purchase)(?:\/|$)/;
    // utils/epicPurchaseDone.ts, LAUNCHER_PROMPT_SELECTOR
    const LAUNCHER_PROMPT = "#launcher-onboard-install-prompt-title, #launcher-onboard-rewards-intro-title, #launcher-onboard-install-retry-title";

    // utils/helpers.ts, sameOriginFrameDocuments: cross-origin frames such as hCaptcha's are skipped.
    const frames = Array.from(document.querySelectorAll("iframe")).flatMap((frame) => {
        try {
            return frame.contentDocument ? [frame.contentDocument] : [];
        } catch {
            return [];
        }
    });
    const roots = [document, ...frames];

    // utils/helpers.ts, isCaptchaShown: Epic's pages always carry a 0x0 hCaptcha frame, and a solved
    // challenge's frame keeps its size but is hidden.
    const isCaptchaShown = (root) => Array.from(root.querySelectorAll('iframe[src*="hcaptcha.com"]')).some((frame) => {
        const rect = frame.getBoundingClientRect();
        const isHidden = frame.ownerDocument.defaultView?.getComputedStyle(frame).visibility === "hidden";
        return rect.width > 0 && rect.height > 0 && !isHidden;
    });

    // utils/epicOrderTotal.ts, checkoutDocuments and isLoadedPage. Upstream never counts the top page, which
    // is the product page there; here the owner may also land on a checkout page of its own.
    const checkout = roots.filter((doc) => /^https?:$/.test(doc.location?.protocol || "")
        && CHECKOUT_PATH.test(doc.location.pathname));

    // utils/epicOrderTotal.ts, readOrder, without its "Total" row check.
    const checkoutButtons = checkout.flatMap((doc) => Array.from(doc.querySelectorAll("button")));
    const isPaid = checkoutButtons.some((button) => {
        const label = normalize(button.textContent);
        return PAID_ORDER.has(label) || PAID_ORDER_PATTERN.test(label);
    });
    const isFree = checkoutButtons.some((button) => !button.disabled && FREE_ORDER.has(normalize(button.textContent)));

    // utils/epicPurchaseDone.ts, readEpicPurchaseDone. innerText leaves out the translations the page embeds
    // in a <script>. Its third signal, "In Library", is the owned count, compared in Rust.
    let done = null;
    if (roots.some((root) => DONE.some((phrase) => normalize(root.body?.innerText).includes(phrase)))) done = "confirmed";
    else if (roots.some((root) => root.querySelector(LAUNCHER_PROMPT))) done = "launcher prompt";

    // utils/loginState.ts, readEpicLoginState and isEpicSitePage: the attribute appears only once the header
    // hydrates, and /site/ pages are no store pages.
    const loginAttribute = /^\/site\//.test(location.pathname)
        ? null
        : document.querySelector("egs-navigation")?.getAttribute("isloggedin");

    // Epic's sign-in page goes by its name alone, and so does its page that asks for a code, known by its path or its field: nobody has seen it here yet.
    const isSignIn = location.origin === "https://www.epicgames.com" && /^\/id\/login(\/|$)/.test(location.pathname);
    const isCodeWanted = isSignIn && (/^\/id\/login\/mfa(\/|$)/.test(location.pathname) || document.querySelector('input[name="code-input-0"]') !== null);

    // Where Epic asks a user it remembers which account to go on with, and waits for a click. By its path in the page's script, not seen here yet.
    const isAccountAsked = isSignIn && /^\/id\/login\/switch-account(\/|$)/.test(location.pathname);

    return JSON.stringify({
        origin: location.origin,
        // Only pages that name no account: a profile's path holds its id.
        path: isCodeWanted ? "/id/login/mfa" : isAccountAsked ? "/id/login/switch-account" : isSignIn ? "/id/login" : /^(\/[a-z]{2}(-[A-Z]{2})?)?\/(p|purchase|free-games)(\/|$)/.test(location.pathname) ? location.pathname : '(other)',
        signed_in: loginAttribute == null ? null : loginAttribute === "true",
        security_check: SECURITY_CHECK_TITLE.test(document.title.trim()) || document.querySelector(SECURITY_CHECK) !== null,
        captcha: roots.some(isCaptchaShown),
        checkout_path: checkout.length > 0 ? checkout[0].location.pathname : null,
        order: isPaid ? "paid" : isFree ? "free" : null,
        done,
        // utils/helpers.ts, countEpicOwnedButtons
        owned: Array.from(document.querySelectorAll(BUY_BUTTON)).filter((button) => OWNED.has(normalize(button.textContent))).length,
        user_agent: navigator.userAgent,
    });
})()
