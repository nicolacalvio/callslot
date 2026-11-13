FROM rust:1-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake g++ make ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY third_party/pffft /src/third_party/pffft
COPY third_party/mbelib-neo /src/third_party/mbelib-neo
RUN cmake -S /src/third_party/mbelib-neo -B /src/third_party/mbelib-neo/build \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
        -DFETCHCONTENT_SOURCE_DIR_MBELIB_PFFFT=/src/third_party/pffft \
    && cmake --build /src/third_party/mbelib-neo/build --target mbe-static -j2
COPY air /src/air
WORKDIR /src/air
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libgcc-s1 libcodec2-1.0 libgsm1 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/air/target/release/callslot-air /usr/local/bin/callslot-air
COPY --from=build /src/air/target/vocoder/libcallslot-vocoder.so /usr/local/lib/libcallslot-vocoder.so
ENV CALLSLOT_BIND=0.0.0.0:8770
ENV CALLSLOT_VOCODER=/usr/local/lib/libcallslot-vocoder.so
EXPOSE 8770
RUN install -d -m 0700 -o nobody -g nogroup /var/log/callslot
USER nobody
ENTRYPOINT ["/usr/local/bin/callslot-air"]
