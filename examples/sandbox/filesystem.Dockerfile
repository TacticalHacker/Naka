# A Docker image with the MCP file server already installed, for running it
# in Naka's sandbox. Build it once from the repo folder:
#
#   docker build -t naka-files -f examples/sandbox/filesystem.Dockerfile .
#
# The server is installed while building, so the box needs no network when
# it runs. See "Sandbox" in docs/reference/config.md.
FROM node:22-slim

# pnpm comes with Node through Corepack. PNPM_HOME is where global packages
# go, and its bin folder holds their commands, so both join the PATH.
ENV PNPM_HOME=/pnpm
ENV PATH=/pnpm/bin:/pnpm:$PATH
RUN corepack enable \
    && pnpm add -g @modelcontextprotocol/server-filesystem

# Run as the image's ordinary user, not root.
USER node
