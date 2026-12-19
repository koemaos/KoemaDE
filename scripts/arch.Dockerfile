# Arch Linux build and test image, used by scripts/check-arch.sh: the base of the KoemaOS.
# Only Arch's own packages: Rust, the Smithay/Wayland stack, GTK4 and gtk4-layer-shell for the
# shell, gettext for translations, Pango, Cairo and the Inter font for the frames Koema Comp draws,
# Mesa's software rasterizer (llvmpipe, surfaceless EGL) for offscreen render tests, and XWayland
# for X11 apps; its sockets go in /tmp/.X11-unix, which nothing else creates here.
# dbus: the private bus the shell's tests start (koema-shell/tests/private_bus).
# at-spi2-core: the accessibility registry the Painel's tests start on such a bus
# (koema-painel/tests/seen).
# libpulse: the Ilha's volume (libpulse on GLib's loop) and pactl. pipewire and pipewire-pulse:
# the private sound server the volume's tests start (koema-shell/tests/private_sound), with null
# sinks only.
# polkit: libpolkit-agent-1, which the Koema Shell's authentication agent links.
# libsoup3 (the weather's HTTP client) and glib-networking (the TLS and proxy GIO loads for it).
# flatpak: libflatpak, which the Loja's Flatpak helper (koema-flatpak) links.
# Not pinned to a date: the KoemaOS follows Arch, so the check takes Arch as it is when the image
# is built; Docker keeps that build until this file changes.
FROM archlinux:base-devel
RUN pacman -Syu --noconfirm --needed \
    rust git \
    wayland libxkbcommon xkeyboard-config systemd-libs libinput mesa seatd libdisplay-info \
    pixman libdrm \
    gtk4 gtk4-layer-shell gettext \
    pango cairo inter-font ttf-dejavu \
    xorg-xwayland \
    dbus at-spi2-core \
    libpulse pipewire pipewire-pulse \
    polkit \
    libsoup3 glib-networking \
    flatpak \
 && pacman -Scc --noconfirm \
 && install -d -m 1777 /tmp/.X11-unix
# en_US.UTF-8: the one locale besides C that the English tests need (glibc ignores LANGUAGE in C and
# C.UTF-8), and the language the KoemaOS installs for English. es_MX.UTF-8 is the same for the
# Spanish test of the Painel.
# The Docker image's pacman.conf does not extract the locale definitions (NoExtract), so glibc is
# installed again with them, or es_MX has no definition to generate from.
RUN sed -i '/^NoExtract.*i18n/d' /etc/pacman.conf && pacman -Sy --noconfirm glibc \
 && pacman -Scc --noconfirm
RUN sed -i -e 's/^#en_US.UTF-8 UTF-8/en_US.UTF-8 UTF-8/' -e 's/^#es_MX.UTF-8 UTF-8/es_MX.UTF-8 UTF-8/' /etc/locale.gen && locale-gen \
 && locale -a | grep -qx en_US.utf8 && locale -a | grep -qx es_MX.utf8
# The user check-arch.sh runs the container as, passed in by it: dbus-daemon looks its uid up and
# refuses every connection when the password database has no such user.
ARG UID=1000
ARG GID=1000
RUN groupadd -o -g "$GID" koema && useradd -o -u "$UID" -g "$GID" -d /cache/home -M koema
