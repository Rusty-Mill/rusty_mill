# The trusted publisher supplies an official Ubuntu linux/amd64 digest.
ARG UBUNTU_DIGEST
FROM ubuntu@${UBUNTU_DIGEST}
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
COPY native-packages.txt /tmp/rusty-mill-native-packages.txt
RUN mapfile -t natives < /tmp/rusty-mill-native-packages.txt; \
    apt-get -o Acquire::Retries=2 -o Acquire::https::Timeout=20 update; \
    DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=2 install -y \
      ca-certificates git curl sudo python3 build-essential pkg-config libcap2-bin valgrind "${natives[@]}"; \
    if [[ -n "$(getcap /usr/bin/gnome-keyring-daemon)" ]]; then \
      setcap -r /usr/bin/gnome-keyring-daemon; \
    fi; \
    apt-get clean; \
    rm -rf /var/lib/apt/lists/* /tmp/rusty-mill-native-packages.txt
