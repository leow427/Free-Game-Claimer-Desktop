// The bundle for a page's frames: only the content scripts upstream runs in them (Microsoft's redeem form).
import microsoft from "@/entrypoints/microsoft.content.ts";
import { runContentScripts } from "./run-scripts";

if (window !== window.top) runContentScripts({ microsoft });
