# Lootnap on a desktop of its own, shown as a web page behind a login: docs/container.md. From the repository's folder:
#   docker build -f container/Dockerfile -t lootnap .

FROM node:22-slim AS pages
WORKDIR /lootnap
COPY package.json package-lock.json ./
RUN npm ci
COPY icons icons
COPY page page
COPY scripts scripts
COPY upstream/wxt-dev-wxt upstream/wxt-dev-wxt
RUN npm run bundle

# The same system as the last stage, so that Lootnap meets the libraries it was built with.
FROM ubuntu:24.04 AS app
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates build-essential pkg-config libwebkit2gtk-4.1-dev libayatana-appindicator3-dev libdbus-1-dev
COPY --from=rust:1.99-slim-bookworm /usr/local/rustup /usr/local/rustup
COPY --from=rust:1.99-slim-bookworm /usr/local/cargo /usr/local/cargo
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
WORKDIR /lootnap
# Not the whole folder: a change to the image's own files does not compile Lootnap anew.
COPY Cargo.toml Cargo.lock build.rs tauri.conf.json tauri.linux.conf.json package.json package-lock.json ./
COPY icons icons
COPY page page
COPY scripts scripts
COPY upstream/wxt-dev-wxt upstream/wxt-dev-wxt
COPY src src
COPY --from=pages /lootnap/dist dist
# Only for a test of its updates: another update key and server (scripts/try-update.mjs).
ARG TAURI_CONFIG
# touch: cargo goes by the files' times, and would keep the last build's program when an older version is built after it.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/lootnap/target \
    touch build.rs src/main.rs && cargo build --release --locked && install -s target/release/lootnap /usr/bin/lootnap

FROM jlesage/baseimage-gui:ubuntu-24.04-v4.15.4@sha256:c20071b2ea635a80fbf0ceba3cfae40c1478a5426c8c6c329230dc7e3248847e AS lootnap
# After the libraries Lootnap is linked to: what an ordinary Ubuntu desktop gives its browser engine (graphics without a graphics
# card, video, fonts), then what looks for a store's window, and the way notifications take to a phone.
RUN add-pkg \
    ca-certificates libwebkit2gtk-4.1-0 libayatana-appindicator3-1 libdbus-1-3 \
    libgl1-mesa-dri libegl1 libgles2 gstreamer1.0-plugins-good gstreamer1.0-gl gstreamer1.0-libav \
    fonts-liberation fonts-noto-core fonts-noto-color-emoji adwaita-icon-theme \
    x11-utils wmctrl dunst apprise procps locales \
    && localedef -i en_US -f UTF-8 en_US.UTF-8
COPY --from=app /usr/bin/lootnap /usr/bin/lootnap
COPY container/rootfs/ /
COPY icons/icon.ico /opt/noVNC/app/images/icons/favicon.ico
COPY icons/128x128@2x.png /opt/noVNC/login/logo.png
# The stores' sign-ins are behind this page, so it has a login and HTTPS, and VNC, the base's second way in, is off.
# KEEP_APP_RUNNING: Lootnap starts again if it ends, as after an update of itself. LOOTNAP_CONTAINER: its window is a web page (src/web.rs).
# The number is that of the files here which Lootnap asks for (src/container.rs).
ENV SECURE_CONNECTION=1 WEB_AUTHENTICATION=1 WEB_AUTHENTICATION_USERNAME=lootnap VNC_LISTENING_PORT=-1 \
    KEEP_APP_RUNNING=1 LOOTNAP_CONTAINER=2
RUN set-cont-env APP_NAME "Lootnap"
# The base lets every window fill the desktop, without a title bar. Not one at work, whose page keeps the size it has on a computer.
RUN sed-patch 's|^</applications>|  <application type="normal"><focus>yes</focus></application>\n  <application title="Lootnap: *"><maximized>false</maximized></application>\n</applications>|' \
    /opt/base/etc/openbox/rc.xml.template \
    && sed-patch 's|^\t# Access to favicons\.|\tinclude /etc/lootnap/page.conf;\n\n&|' /opt/base/etc/nginx/default_site.conf
LABEL org.opencontainers.image.title="Lootnap" \
    org.opencontainers.image.source="https://github.com/leow427/Lootnap" \
    org.opencontainers.image.licenses="GPL-3.0-only"

# The fake store (docs/claiming.md) in the finished image, on its desktop: container/play.sh
FROM lootnap AS play
RUN add-pkg gcc libc6-dev pkg-config libwebkit2gtk-4.1-dev dbus-daemon imagemagick iproute2 xvfb openbox
COPY --from=pages /usr/local/bin/node /usr/local/bin/node
# The browser of whoever looks at Lootnap's page.
COPY --from=pages /lootnap/node_modules/playwright-core /lootnap/node_modules/playwright-core
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/browsers
RUN node /lootnap/node_modules/playwright-core/cli.js install --with-deps --only-shell chromium
# Whose sign-ins a test copy records (fake-store/app.mjs).
COPY tauri.conf.json /lootnap/tauri.conf.json
COPY fake-store /lootnap/fake-store
COPY upstream/wxt-dev-wxt /lootnap/upstream/wxt-dev-wxt
COPY container/play/startapp.sh /startapp.sh
COPY container/play/no-real-stores.sh /etc/cont-init.d/60-no-real-stores.sh
RUN mkdir -m 777 /lootnap/target
ENV KEEP_APP_RUNNING=0

FROM lootnap
