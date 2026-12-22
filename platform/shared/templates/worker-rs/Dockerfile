FROM ubuntu:24.04 AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential ca-certificates curl git librdkafka-dev libssl-dev pkg-config && \
    rm -rf /var/lib/apt/lists/*
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
    sh -s -- -y --profile minimal --default-toolchain 1.90.0
ENV PATH="/root/.cargo/bin:${PATH}"
WORKDIR /src
COPY {{dir}} ./
RUN cargo build --release

FROM ubuntu:24.04
RUN apt-get update && apt-get install -y librdkafka1 ca-certificates && \
    rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/{{binary}} /usr/local/bin/{{binary}}
USER 65534
CMD ["/usr/local/bin/{{binary}}"]
