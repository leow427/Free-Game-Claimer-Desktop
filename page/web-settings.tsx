// In place of upstream's FrequencySelect, which stands right below "Notify about new games" (scripts/bundle.mjs). On a server's page the
// settings say what is otherwise there, also in the window of a connected computer: whose clock the hour is of, and whom notifications reach.
import type { ComponentProps } from "react";
import FrequencySelect from "@/entrypoints/components/FrequencySelect.tsx";
import { ClaimFrequency } from "@/entrypoints/enums/claimFrequency.ts";
import { formatLocale } from "@/entrypoints/utils/i18n.ts";
import { hourLabel, yourTime } from "./server-time";

// From Rust, on the page of a server only (src/web.rs).
declare const __lootnapIsSilent: boolean | undefined;

const HOW_TO_SET_IT = "https://github.com/leow427/Lootnap#on-a-server-at-home-with-docker";

export default function Schedule(props: ComponentProps<typeof FrequencySelect>) {
    const { value, claimHour } = props;
    const yours = value === ClaimFrequency.DAILY && claimHour !== null ? yourTime(claimHour, new Date(), formatLocale()) : undefined;
    return (
        <>
            {typeof __lootnapIsSilent !== "undefined" && __lootnapIsSilent && (
                <p className="hint switch-hint">
                    Notifications only reach computers that are connected to this server until you set LOOTNAP_NOTIFY_URLS in its compose.yaml.{" "}
                    <a href={HOW_TO_SET_IT} target="_blank" rel="noopener noreferrer">How to do that</a>
                </p>
            )}
            <FrequencySelect {...props}/>
            {yours && <p className="hint">{hourLabel(claimHour!, formatLocale())} is your server's time. For you that is {yours}.</p>}
        </>
    );
}
