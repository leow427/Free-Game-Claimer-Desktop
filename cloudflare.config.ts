// Read by `cf deploy ./site`. A plain object, so Lootnap doesn't need the cf package just for its types.
// Security headers are in site/_headers.
export default {
    worker: {
        // Its name from before the app was called Lootnap. Nobody sees it, and a new name would make a second worker.
        name: "fgcd",
        compatibilityDate: "2026-12-01",
        // The second one is the old address, for links that are out there.
        domains: ["lootnap.leowalsh.dev", "fgcd.leowalsh.dev"],
        workersDev: false,
        previewUrls: false,
    },
};
