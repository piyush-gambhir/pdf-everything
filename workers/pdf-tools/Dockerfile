# syntax=docker/dockerfile:1

# Built for the machine it runs on, arm64 or amd64:
#   docker build -t pdf-tools workers/pdf-tools

FROM alpine:3.25.1@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e AS base

# PDFium without V8 and XFA, built from Google's sources by github.com/bblanchon/pdfium-binaries.
# To update: take a newer release, and the digests that GitHub lists for its two files.
FROM base AS pdfium
ARG TARGETARCH
ARG PDFIUM=8244
ARG PDFIUM_ARM64=54b61fb0ccc83d566e13833de78335286562ec1a56111f5acc338c38a39326db
ARG PDFIUM_AMD64=5105ff1748df6398716b27d3dc430209dbdc6ce1e5f5865336e3835996282b7c
RUN apk add --no-cache binutils
RUN set -eu; \
    case "$TARGETARCH" in \
      arm64) name=arm64 digest=$PDFIUM_ARM64 ;; \
      amd64) name=x64 digest=$PDFIUM_AMD64 ;; \
      *) echo "no PDFium for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    mkdir /pdfium; cd /pdfium; \
    wget -q -O /tmp/pdfium.tgz "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$PDFIUM/pdfium-linux-musl-$name.tgz"; \
    echo "$digest  /tmp/pdfium.tgz" | sha256sum -c -; \
    tar xzf /tmp/pdfium.tgz; \
    strip --strip-unneeded lib/libpdfium.so

FROM base AS fonts
RUN apk add --no-cache \
    font-noto font-noto-arabic font-noto-bengali font-noto-cjk font-noto-devanagari \
    font-noto-gujarati font-noto-gurmukhi font-noto-hebrew font-noto-kannada \
    font-noto-malayalam font-noto-tamil font-noto-telugu font-noto-thai
# Both weights of each, but one of the large Chinese, Japanese and Korean font.
RUN set -eu; mkdir /fonts; cd /usr/share/fonts/noto; \
    for script in '' Arabic Bengali Devanagari Gujarati Gurmukhi Hebrew Kannada Malayalam Tamil \
      Telugu Thai; do \
      cp "NotoSans$script-Regular.ttf" "NotoSans$script-Bold.ttf" /fonts/; \
    done; \
    cp NotoSansCJK-Regular.ttc /fonts/

FROM rust:1.101.0-alpine3.25@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997 AS build
RUN apk add --no-cache build-base dav1d-dev pkgconf
# PDFium is loaded at run time, which a static program cannot do.
ENV RUSTFLAGS="-C target-feature=-crt-static"
# `--build-arg PROFILE=quick` is for images that are only tested.
ARG PROFILE=release
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY tests/*.rs ./tests/
COPY tests/common ./tests/common
# With the licences of the crates that end up in the program.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target,id=pdf-tools-$TARGETARCH \
    set -eu; cargo build --profile "$PROFILE" --locked --jobs 6; \
    cp "target/$PROFILE/pdf-tools" /pdf-tools; \
    cargo tree --locked --edges normal --prefix none --format '{p}' | sort -u \
      | while read -r name version _; do \
        for file in /usr/local/cargo/registry/src/*/"$name-${version#v}"/LICEN[CS]E* \
          /usr/local/cargo/registry/src/*/"$name-${version#v}"/COPYING*; do \
          if [ -f "$file" ]; then mkdir -p "/licences/$name"; cp "$file" "/licences/$name/"; fi; \
        done; \
      done

# `docker build --target test` runs the unit tests, with the fonts they draw with.
FROM build AS test
COPY --from=fonts /fonts /fonts
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target,id=pdf-tools-$TARGETARCH \
    cargo test --locked

# Only what the program loads, laid out as in the end image.
FROM build AS files
RUN set -eu; mkdir -p /files/lib /files/usr/lib /files/usr/local/bin /files/usr/local/lib; \
    cp -a /lib/ld-musl-*.so.1 /lib/libc.musl-*.so.1 /files/lib/; \
    cp -L /usr/lib/libgcc_s.so.1 /usr/lib/libdav1d.so.7 /files/usr/lib/; \
    cp /pdf-tools /files/usr/local/bin/
COPY --from=pdfium /pdfium/lib/libpdfium.so /files/usr/local/lib/
COPY --from=pdfium /pdfium/LICENSE /pdfium/licenses /files/usr/share/licenses/pdfium/
COPY licences /files/usr/share/licenses/
RUN cp -R /licences /files/usr/share/licenses/crates

FROM scratch
LABEL org.opencontainers.image.source="https://github.com/piyush-gambhir/pdf-everything" \
      org.opencontainers.image.description="PDF operations without a browser" \
      org.opencontainers.image.licenses="MIT"
COPY --from=files /files/ /
COPY --from=fonts /fonts /fonts
ENV PORT=8020
USER 65532:65532
EXPOSE 8020
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD ["/usr/local/bin/pdf-tools", "health"]
ENTRYPOINT ["/usr/local/bin/pdf-tools"]
