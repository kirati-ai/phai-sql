#!/bin/sh
# Installs Phai SQL Server on Linux, run as root from the unpacked folder:
#   sh install.sh            install (or upgrade) and start it as a service
#   sh install.sh --remove   stop it and take it away (the data folder is kept)
# What it does: the program to /usr/local/bin, a system user phai-sql, the data folder
# /var/lib/phai-sql (mode 700), and the service for systemd or OpenRC (Alpine), whichever this
# computer runs. On a first install it asks for the password of the user admin.
set -eu

BIN=/usr/local/bin/phai-sql-server
DATA=/var/lib/phai-sql
USER_NAME=phai-sql
HERE=$(cd "$(dirname "$0")" && pwd)

if [ "$(id -u)" != 0 ]; then
    echo "Run as root (sudo sh install.sh)." >&2
    exit 1
fi

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    INIT=systemd
elif command -v openrc-run >/dev/null 2>&1 || [ -x /sbin/openrc-run ]; then
    INIT=openrc
else
    INIT=none
fi

stop_service() {
    case $INIT in
        systemd) systemctl stop phai-sql 2>/dev/null || true ;;
        openrc) rc-service phai-sql stop 2>/dev/null || true ;;
    esac
}

if [ "${1:-}" = "--remove" ]; then
    stop_service
    case $INIT in
        systemd)
            systemctl disable phai-sql 2>/dev/null || true
            rm -f /etc/systemd/system/phai-sql.service
            systemctl daemon-reload
            ;;
        openrc)
            rc-update del phai-sql default 2>/dev/null || true
            rm -f /etc/init.d/phai-sql
            ;;
    esac
    rm -f "$BIN"
    echo "Removed. The data in $DATA and the settings in /etc/conf.d/phai-sql or /etc/default/phai-sql are kept."
    exit 0
fi

# The user the server runs as: no login, no shell.
if ! id "$USER_NAME" >/dev/null 2>&1; then
    if command -v useradd >/dev/null 2>&1; then
        useradd --system --home-dir "$DATA" --no-create-home --shell /sbin/nologin "$USER_NAME"
    else
        addgroup -S "$USER_NAME" 2>/dev/null || true
        adduser -S -D -H -h "$DATA" -s /sbin/nologin -G "$USER_NAME" "$USER_NAME"
    fi
fi

stop_service
install -m 0755 "$HERE/phai-sql-server" "$BIN"
mkdir -p "$DATA"
chown "$USER_NAME:$USER_NAME" "$DATA"
chmod 0700 "$DATA"

# The first password, typed here (the server reads it from the terminal).
if [ ! -e "$DATA/_users.phdb" ]; then
    if [ -t 0 ]; then
        echo "The first user is admin (an owner). Type its password and press Enter (it is not shown):"
        stty -echo 2>/dev/null || true
        "$BIN" "$DATA" --set-password admin || { stty echo 2>/dev/null; exit 1; }
        stty echo 2>/dev/null || true
        echo
        chown -R "$USER_NAME:$USER_NAME" "$DATA"
    else
        echo "No user yet: set one with" >&2
        echo "  $BIN $DATA --set-password admin && chown -R $USER_NAME:$USER_NAME $DATA" >&2
    fi
fi

case $INIT in
    systemd)
        install -m 0644 "$HERE/phai-sql.service" /etc/systemd/system/phai-sql.service
        [ -e /etc/default/phai-sql ] || install -m 0644 "$HERE/phai-sql.conf" /etc/default/phai-sql
        systemctl daemon-reload
        systemctl enable --now phai-sql
        systemctl --no-pager --lines=0 status phai-sql || true
        ;;
    openrc)
        install -m 0755 "$HERE/phai-sql.initd" /etc/init.d/phai-sql
        [ -e /etc/conf.d/phai-sql ] || install -m 0644 "$HERE/phai-sql.conf" /etc/conf.d/phai-sql
        rc-update add phai-sql default
        rc-service phai-sql start
        ;;
    *)
        echo "No systemd or OpenRC here: start it yourself, as the user $USER_NAME:"
        echo "  $BIN $DATA --listen 127.0.0.1:3306"
        ;;
esac

echo
echo "Installed: $("$BIN" --version 2>/dev/null | head -1)"
echo "  data:     $DATA (each .phdb file is one database)"
echo "  listens:  127.0.0.1:3306, and the socket /run/phai-sql/phai-sql.sock"
echo "  settings: /etc/default/phai-sql (systemd) or /etc/conf.d/phai-sql (OpenRC)"
echo "Never open it to the internet: use a VPN for other computers."
