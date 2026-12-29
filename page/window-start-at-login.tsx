// In place of upstream's ListOnlySwitch in the main window: Lootnap's Start at login, unless it is in a container, then that switch.
// On a computer that is connected to a server it is that computer's own.
import { useLayoutEffect, useState } from "react";
import ListOnlySwitch from "@/entrypoints/components/ListOnlySwitch.tsx";
import { call } from "./host";
import { isComputer, own } from "./window-links";
import { storage, storageChanged } from "./window-storage";

// The tray's word for it (src/window.rs). It is in no storage: the system has it.
const KEY = "lootnap:startsAtLogin";

export default function StartAtLogin() {
    const [isOn, setIsOn] = useState<boolean | null>(null);
    // Before the first paint, or the switch would slide from off to on at every opening.
    useLayoutEffect(() => {
        void storage.getItem(KEY).then(setIsOn);
        return storage.watch(KEY, setIsOn);
    }, []);
    const change = (on: boolean) => {
        // Shown at once. The tray then says what is so, which is a change back when it could not be done.
        storageChanged({ [KEY]: on });
        void (isComputer ? own("startAtLogin", { on }) : call("startAtLogin", { on }));
    };
    return (
        <>
            {isOn !== null && (
                <div className="switch-row">
                    <label className="setting-label">
                        <input type="checkbox" role="switch" className="switch" checked={isOn} onChange={(event) => change(event.currentTarget.checked)} />
                        Start at login
                    </label>
                </div>
            )}
            <ListOnlySwitch />
        </>
    );
}
