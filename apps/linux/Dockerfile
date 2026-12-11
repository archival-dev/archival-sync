# Builds and runs the Linux app at its minimum GTK 4.14 and libadwaita 1.5, with a virtual
# display for screenshots. Mount the repository at /src.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential ca-certificates cmake curl pkg-config dpkg-dev \
    libgtk-4-dev libadwaita-1-dev libglib2.0-bin adwaita-icon-theme librsvg2-common \
    fonts-cantarell fonts-dejavu-core \
    xvfb xdotool x11-utils imagemagick dbus dbus-x11 at-spi2-core openbox \
    && rm -rf /var/lib/apt/lists/*
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=/target
RUN cargo install cargo-deb --locked
WORKDIR /src
