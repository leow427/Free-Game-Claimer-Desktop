// In place of upstream's LoginStatus: "Checking…" for a store that is being asked whether the user is still signed in, "No answer lately" for
// one that said so too long ago, and else that one.
import { useLayoutEffect, useState, type ComponentProps } from "react";
import LoginStatus from "@/entrypoints/components/LoginStatus.tsx";
import { browser, storage } from "./window-storage";

// The names of those stores, from Rust (src/claim/recheck.rs), and of the others with when they last said so. In no storage.
const CHECKING_KEY = "lootnap:checking";
const UNCONFIRMED_KEY = "lootnap:unconfirmed";

function useFromRust<Value>(key: string): Value | null {
    const [value, setValue] = useState<Value | null>(null);
    // Before the first paint, or an old "Signed in" would show for a moment.
    useLayoutEffect(() => {
        void storage.getItem(key).then(setValue);
        return storage.watch(key, setValue);
    }, []);
    return value;
}

function lastSaid(at: number | null): string {
    if (at === null) return "Signed in when it last answered";
    const time = new Date(at);
    const language = browser.i18n.getUILanguage();
    const isToday = time.toDateString() === new Date().toDateString();
    const shown = isToday
        ? `at ${time.toLocaleTimeString(language, { hour: "numeric", minute: "2-digit" })}`
        : time.toLocaleString(language, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
    return `Signed in when it last answered, ${shown}`;
}

export default function LoginStatusOrChecking(props: ComponentProps<typeof LoginStatus>) {
    const checking = useFromRust<string[]>(CHECKING_KEY);
    const unconfirmed = useFromRust<Record<string, number | null>>(UNCONFIRMED_KEY);
    if (checking?.includes(props.platform)) return <span className="login-status checking">Checking…</span>;
    const saidAt = unconfirmed?.[props.platform];
    if (saidAt !== undefined) return <span className="login-status checking" title={lastSaid(saidAt)}>No answer lately</span>;
    return <LoginStatus {...props}/>;
}
