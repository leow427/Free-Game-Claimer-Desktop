# FGCD on a desktop of its own, shown as a web page behind a login: docs/container.md. From the repository's folder:
#   docker build -f container/Dockerfile -t fgcd .

FROM node:22-slim AS pages
WORKDIR /fgcd
COPY package.json package-lock.json ./
RUN npm ci
COPY icons icons
COPY page page
COPY scripts scripts
COPY upstream/wxt-dev-wxt upstream/wxt-dev-wxt
RUN npm run bundle

# The same system as the last stage, so that FGCD meets the libraries it was built with.
FROM ubuntu:24.04 AS app
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates build-essential pkg-config libwebkit2gtk-4.1-dev libayatana-appindicator3-dev libdbus-1-dev
COPY --from=rust:1.99-slim-bookworm /usr/local/rustup /usr/local/rustup
COPY --from=rust:1.99-slim-bookworm /usr/local/cargo /usr/local/cargo
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
WORKDIR /fgcd
# Not the whole folder: a change to the image's own files does not compile FGCD anew.
COPY Cargo.toml Cargo.lock build.rs tauri.conf.json tauri.linux.conf.json package.json package-lock.json ./
COPY icons icons
COPY page page
COPY scripts scripts
COPY upstream/wxt-dev-wxt upstream/wxt-dev-wxt
COPY src src
COPY --from=pages /fgcd/dist dist
# Not a .deb: only an installed one updates itself, and here a new image does that.
# touch: cargo goes by the files' times, and would keep the last build's program when an older version is built after it.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/fgcd/target \
    touch build.rs src/main.rs && cargo build --release --locked && install -s target/release/fgcd /usr/bin/fgcd

FROM jlesage/baseimage-gui:ubuntu-24.04-v4.15.4@sha256:c20071b2ea635a80fbf0ceba3cfae40c1478a5426c8c6c329230dc7e3248847e AS fgcd
# After the libraries FGCD is linked to: what an ordinary Ubuntu desktop gives its browser engine (graphics without a graphics
# card, video, fonts), then what looks for a store's window, and the way notifications take to a phone.
RUN add-pkg \
    libwebkit2gtk-4.1-0 libayatana-appindicator3-1 libdbus-1-3 \
    libgl1-mesa-dri libegl1 libgles2 gstreamer1.0-plugins-good gstreamer1.0-gl gstreamer1.0-libav \
    fonts-liberation fonts-noto-core fonts-noto-color-emoji adwaita-icon-theme \
    x11-utils wmctrl dunst apprise procps locales \
    && localedef -i en_US -f UTF-8 en_US.UTF-8
COPY --from=app /usr/bin/fgcd /usr/bin/fgcd
COPY container/rootfs/ /
COPY icons/icon.ico /opt/noVNC/app/images/icons/favicon.ico
COPY icons/128x128@2x.png /opt/noVNC/login/logo.png
# The stores' sign-ins are behind this page, so it has a login and HTTPS, and VNC, the base's second way in, is off.
# KEEP_APP_RUNNING: FGCD starts again if it ends. FGCD_CONTAINER: its window is a web page (src/web.rs).
ENV SECURE_CONNECTION=1 WEB_AUTHENTICATION=1 WEB_AUTHENTICATION_USERNAME=fgcd VNC_LISTENING_PORT=-1 \
    KEEP_APP_RUNNING=1 FGCD_CONTAINER=1
RUN set-cont-env APP_NAME "Free Game Claimer Desktop"
# The base lets every window fill the desktop, without a title bar. Not one at work, whose page keeps the size it has on a computer.
RUN sed-patch 's|^</applications>|  <application type="normal"><focus>yes</focus></application>\n  <application title="Free Game Claimer Desktop: *"><maximized>false</maximized></application>\n</applications>|' \
    /opt/base/etc/openbox/rc.xml.template \
    && sed-patch 's|^\t# Access to favicons\.|\tinclude /etc/fgcd/page.conf;\n\n&|' /opt/base/etc/nginx/default_site.conf
LABEL org.opencontainers.image.title="Free Game Claimer Desktop" \
    org.opencontainers.image.source="https://github.com/leow427/Free-Game-Claimer-Desktop" \
    org.opencontainers.image.licenses="GPL-3.0-only"

# The fake store (docs/claiming.md) in the finished image, on its desktop: container/play.sh
FROM fgcd AS play
RUN add-pkg gcc libc6-dev pkg-config libwebkit2gtk-4.1-dev dbus-daemon imagemagick iproute2
COPY --from=pages /usr/local/bin/node /usr/local/bin/node
# The browser of whoever looks at FGCD's page.
COPY --from=pages /fgcd/node_modules/playwright-core /fgcd/node_modules/playwright-core
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/browsers
RUN node /fgcd/node_modules/playwright-core/cli.js install --with-deps --only-shell chromium
COPY fake-store /fgcd/fake-store
COPY upstream/wxt-dev-wxt /fgcd/upstream/wxt-dev-wxt
COPY container/play/startapp.sh /startapp.sh
COPY container/play/no-real-stores.sh /etc/cont-init.d/60-no-real-stores.sh
RUN mkdir -m 777 /fgcd/target
ENV KEEP_APP_RUNNING=0

FROM fgcd
