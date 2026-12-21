// The bundle every store page gets as an initialization script, so it starts at document start on each page load.
import { contentScripts } from "./content-scripts";
import { runContentScripts } from "./run-scripts";

// WebView2 also gives a main-frame script to the frames; those have their own bundle (frame.ts).
if (window === window.top) runContentScripts(contentScripts);
