# syntax=docker/dockerfile:1

# Two images from one program, without a base system, for linux/arm64 and linux/amd64 from either:
#
#   docker build --target server -t pdf-everything service
#   docker build --target lambda --provenance=false --sbom=false -t pdf-everything-lambda service
#
# `server` has the public API, the internal protocols and all tools. `lambda` answers AWS Lambda and
# only renders. `--build-arg PROFILE=quick` compiles much faster, for tests.

ARG RUST_IMAGE=rust:1.101.0-alpine3.25@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997
ARG ALPINE_IMAGE=alpine:3.25.1@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e
ARG XX_IMAGE=tonistiigi/xx:1.9.0@sha256:c64defb9ed5a91eacb37f96ccc3d4cd72521c4bd18d5442905b95e2226b0e707

FROM --platform=$BUILDPLATFORM ${XX_IMAGE} AS xx

FROM --platform=$BUILDPLATFORM ${RUST_IMAGE} AS tools
COPY --from=xx / /
RUN apk add --no-cache clang lld git pkgconf
WORKDIR /src
ARG TARGETPLATFORM
RUN xx-apk add --no-cache musl-dev gcc g++ dav1d-dev

FROM tools AS build
ARG PROFILE=release
ARG JOBS=
# `crash-test`, only for tests.
ARG FEATURES=
COPY .cargo ./.cargo
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# A proof of a template is only good for these fonts.
COPY fonts/SHA256SUMS ./fonts/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/target,id=pdf-everything-$TARGETPLATFORM \
    set -eu; \
    xx-cargo build --profile "$PROFILE" --locked --target-dir /target ${JOBS:+--jobs "$JOBS"} ${FEATURES:+--features "$FEATURES"} -p pdf-everything; \
    cp "/target/$(xx-cargo --print-target-triple)/$PROFILE/pdf-everything" /pdf-everything; \
    xx-verify /pdf-everything; \
    # With the licences of the crates that end up in the program.
    cargo tree --locked -p pdf-everything --edges normal --prefix none --format '{p}' | sort -u \
      | while read -r name version _; do \
        for file in /usr/local/cargo/registry/src/*/"$name-${version#v}"/LICEN[CS]E* \
          /usr/local/cargo/registry/src/*/"$name-${version#v}"/COPYING* \
          /usr/local/cargo/git/checkouts/"$name"-*/*/LICEN[CS]E*; do \
          if [ -f "$file" ]; then mkdir -p "/licences/$name"; cp "$file" "/licences/$name/"; fi; \
        done; \
      done

# Only what the program loads.
FROM build AS files
RUN set -eu; mkdir -p /files/lib /files/usr/lib /files/usr/bin /files/usr/share/licenses; \
    root=$(xx-info sysroot); \
    cp -a "$root"lib/ld-musl-*.so.1 "$root"lib/libc.musl-*.so.1 /files/lib/; \
    cp -L "$root"usr/lib/libgcc_s.so.1 "$root"usr/lib/libdav1d.so.7 /files/usr/lib/; \
    cp /pdf-everything /files/usr/bin/; \
    cp -R /licences /files/usr/share/licenses/crates
COPY crates/pdf-tools/licences/dav1d.txt /files/usr/share/licenses/

# PDFium without V8 and XFA, built from Google's sources by github.com/bblanchon/pdfium-binaries.
# To update: take a newer release, and the digests that GitHub lists for its two files.
FROM --platform=$BUILDPLATFORM ${ALPINE_IMAGE} AS pdfium
ARG TARGETARCH
ARG PDFIUM=8244
ARG PDFIUM_ARM64=54b61fb0ccc83d566e13833de78335286562ec1a56111f5acc338c38a39326db
ARG PDFIUM_AMD64=5105ff1748df6398716b27d3dc430209dbdc6ce1e5f5865336e3835996282b7c
RUN apk add --no-cache llvm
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
    "$(ls /usr/lib/llvm*/bin/llvm-strip | head -1)" --strip-unneeded lib/libpdfium.so; \
    mkdir -p /files/usr/local/lib /files/usr/share/licenses/pdfium; \
    cp lib/libpdfium.so /files/usr/local/lib/; \
    cp -R LICENSE licenses /files/usr/share/licenses/pdfium/

# The page that shows the OpenAPI document. The digest is the one in the npm registry.
FROM --platform=$BUILDPLATFORM ${ALPINE_IMAGE} AS docs
ARG SWAGGER_UI=5.36.0
ARG SWAGGER_UI_SHA512=2edebf29bd205e62dd89a6cb86fb28e157493fd57ba89581d33874833797515dfe08c393ccc9afa494525cdec40237f08b1c26a22f5ecc36cb1e27b10bb940f4
RUN set -eu; mkdir /docs; cd /tmp; \
    wget -q -O ui.tgz "https://registry.npmjs.org/swagger-ui-dist/-/swagger-ui-dist-$SWAGGER_UI.tgz"; \
    echo "$SWAGGER_UI_SHA512  ui.tgz" | sha512sum -c -; \
    tar xzf ui.tgz; cd package; \
    cp swagger-ui.css swagger-ui-bundle.js swagger-ui-standalone-preset.js favicon-32x32.png \
      favicon-16x16.png LICENSE NOTICE /docs/

# The fonts that documents are rendered with: those of the Chromium image. The sums hold them to
# the very same files.
FROM --platform=$BUILDPLATFORM ${ALPINE_IMAGE} AS make-fonts
RUN apk add --no-cache font-freefont font-noto-cjk font-noto-emoji font-opensans py3-fonttools
COPY fonts /in
RUN python3 /in/build.py /usr/share/fonts /in/manrope /fonts \
  && cd /fonts && sha256sum -c /in/SHA256SUMS \
  && cp -R /in/licences /fonts/licences \
  && test "$(find /fonts -name '*.[ot]t[cf]' | wc -l)" -eq "$(wc -l < /in/SHA256SUMS)"

# The fonts of stamps and form fields: both weights of each, but one of the large Chinese, Japanese
# and Korean font, which is there already.
FROM --platform=$BUILDPLATFORM ${ALPINE_IMAGE} AS stamp-fonts
RUN apk add --no-cache \
    font-noto font-noto-arabic font-noto-bengali font-noto-devanagari font-noto-gujarati \
    font-noto-gurmukhi font-noto-hebrew font-noto-kannada font-noto-malayalam font-noto-tamil \
    font-noto-telugu font-noto-thai
RUN set -eu; mkdir /fonts; cd /usr/share/fonts/noto; \
    for script in '' Arabic Bengali Devanagari Gujarati Gurmukhi Hebrew Kannada Malayalam Tamil \
      Telugu Thai; do \
      cp "NotoSans$script-Regular.ttf" "NotoSans$script-Bold.ttf" /fonts/; \
    done; \
    ln -s ../render/noto/NotoSansCJK-Regular.ttc /fonts/

# `--target fonts --output fonts/built` gives them to a build outside Docker.
FROM scratch AS fonts
COPY --from=make-fonts /fonts /render
COPY --from=stamp-fonts /fonts /stamps

# The tests that need the program, its fonts and its libraries, on the machine that builds.
FROM build AS test
ARG JOBS=
COPY --from=fonts /render /render
COPY --from=fonts /stamps /fonts
COPY --from=pdfium /files /
COPY fonts/manrope ./fonts/manrope
COPY fidelity/designs ./fidelity/designs
ENV FONTS_DIR=/render
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/target,id=pdf-everything-test-$TARGETPLATFORM \
    apk add --no-cache dav1d-dev gcc g++ musl-dev && \
    cargo test --workspace --locked --target-dir /target ${JOBS:+--jobs "$JOBS"}

FROM scratch AS base
COPY --from=files /files /
COPY --from=make-fonts /fonts /fonts/render
LABEL org.opencontainers.image.source="https://github.com/piyush-gambhir/pdf-everything" \
      org.opencontainers.image.licenses="MIT"
ENV TEMPLATES_DIR=/templates
ENTRYPOINT ["/usr/bin/pdf-everything"]

# A product adds the templates whose documents are drawn here in a layer of its own:
#
#   FROM ghcr.io/piyush-gambhir/pdf-everything-lambda:0.3.0
#   COPY --chmod=a+rX templates/ /templates/
FROM base AS lambda
LABEL org.opencontainers.image.description="AWS Lambda image for HTML and Markdown to PDF"
CMD ["lambda"]

# Owned by the user of the image before this one, whose volumes stay readable.
FROM --platform=$BUILDPLATFORM ${ALPINE_IMAGE} AS storage
RUN mkdir -p /storage/app/storage && chown -R 1000:1000 /storage/app

FROM base AS server
LABEL org.opencontainers.image.description="PDF operations over HTTP: public API and all tools"
COPY --from=pdfium /files /
COPY --from=stamp-fonts /fonts /fonts/stamps
COPY --from=docs /docs /docs
COPY --from=storage /storage /
ENV STORAGE_DIR=/app/storage
USER 1000:1000
VOLUME ["/app/storage"]
EXPOSE 3001 8010 8020
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD ["/usr/bin/pdf-everything", "health"]
CMD ["serve"]
