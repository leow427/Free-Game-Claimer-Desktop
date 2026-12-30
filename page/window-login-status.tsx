// In place of upstream's LoginStatus: "Checking…" for a store that is being asked whether the user is still signed in, then that one again.
import { useLayoutEffect, useState, type ComponentProps } from "react";
import LoginStatus from "@/entrypoints/components/LoginStatus.tsx";
import { storage } from "./window-storage";

// The names of those stores, from Rust (src/claim/recheck.rs). In no storage.
const KEY = "lootnap:checking";

export default function LoginStatusOrChecking(props: ComponentProps<typeof LoginStatus>) {
    const [checking, setChecking] = useState<string[] | null>(null);
    // Before the first paint, or an old "Signed in" would show for a moment.
    useLayoutEffect(() => {
        void storage.getItem(KEY).then(setChecking);
        return storage.watch(KEY, setChecking);
    }, []);
    if (checking?.includes(props.platform)) return <span className="login-status checking">Checking…</span>;
    return <LoginStatus {...props}/>;
}
