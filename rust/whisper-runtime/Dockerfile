# Build Stage
FROM rust:1.80-slim-bookworm AS builder

# Install build dependencies
RUN apt-get update && apt-get install -y \
    build-essential \
    cmake \
    pkg-config \
    libclang-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy Cargo.toml and other necessary files for caching dependencies
COPY Cargo.toml Cargo.lock ./
# We need to create a dummy main.rs to allow cargo to build the dependencies
RUN mkdir src && echo "fn main() {}" > src/main.rs
RUN cargo build --release

# Copy source code and build the actual project
COPY . .
RUN cargo build --release

# Final Stage
FROM debian:bookworm-slim

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    libclang-dev \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy the binary from the builder stage
COPY --from=builder /app/target/release/subtitles .

# Expose the port
EXPOSE 3333

# Run the application
ENTRYPOINT ["./subtitles"]
