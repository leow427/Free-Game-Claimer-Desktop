// Read by `cf deploy ./site`. A plain object, so FGCD doesn't need the cf package just for its types.
// Security headers are in site/_headers.
export default {
    worker: {
        name: "fgcd",
        compatibilityDate: "2026-12-01",
        domains: ["fgcd.leowalsh.dev"],
        workersDev: false,
        previewUrls: false,
    },
};
