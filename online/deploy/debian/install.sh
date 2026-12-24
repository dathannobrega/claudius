#!/bin/sh
# Installs or updates the server on Debian 13, as root:
#
#   apt-get install -y postgresql nftables
#   mkdir /tmp/new && tar -xzf claudius-server-VERSION.tar.gz -C /tmp/new && sh /tmp/new/online/deploy/debian/install.sh
#
# Settings are in /etc/claudius/world.toml, what the server tells the players in /etc/claudius/panels.toml and the firewall in
# /etc/nftables.conf: none is replaced when it is already there. What the settings say differently from those of the new
# version is shown. To go back to the version before:
# ln -sfn /opt/claudius/releases/OLD /opt/claudius/current, and restore the copy of the database that is made here, because a
# newer version may have changed it.
set -eu
new=$(cd "$(dirname "$0")/../../.." && pwd)
version=$(cat "$new/VERSION")
to=/opt/claudius/releases/$version

id claudius > /dev/null 2>&1 || useradd --system --home-dir /var/lib/claudius --shell /usr/sbin/nologin claudius
cd /
# the user of the system is the user of the database: there is no password
runuser -u postgres -- psql -qAtc "select 1 from pg_roles where rolname = 'claudius'" | grep -q 1 ||
    runuser -u postgres -- createuser claudius
runuser -u postgres -- psql -qAtc "select 1 from pg_database where datname = 'claudius'" | grep -q 1 ||
    runuser -u postgres -- createdb --owner claudius claudius

mkdir -p "$to" /etc/claudius
cp -R "$new/." "$to/"
chown -R root:root "$to"
chmod -R u=rwX,go=rX "$to"
chmod 755 "$to"/bin/* "$to"/online/deploy/debian/*.sh
if [ ! -e /etc/claudius/world.toml ]; then
    sed -e 's|^data_dir = .*|data_dir = "/var/lib/claudius"|' \
        -e 's|^#: url = .*|url = "host=/run/postgresql user=claudius dbname=claudius"|' \
        -e 's|^file = "online/config/panels.toml"|file = "/etc/claudius/panels.toml"|' \
        "$to/online/config/world.toml" > /etc/claudius/world.toml
fi
# a server that was there before only reads it after [panels] in its settings says so: see RELEASES.md
[ -e /etc/claudius/panels.toml ] || install -m 644 "$to/online/config/panels.toml" /etc/claudius/panels.toml
# what the file that is kept says wins over the numbers of this version, also those that a version before put there
settings() { (cd "$to" && runuser -u claudius -- bin/claudius-world --config "$1" check-config); }
settings "$to/online/config/world.toml" > "$to/settings.new"
settings /etc/claudius/world.toml > "$to/settings.kept"
diff "$to/settings.new" "$to/settings.kept" > "$to/settings.diff" ||
    { echo "/etc/claudius/world.toml is not as in $version (<), look at each one (>):"; cat "$to/settings.diff"; }

if systemctl is-active -q claudius-world; then
    systemctl stop claudius-world
    "$to/online/deploy/debian/claudius-backup.sh"
fi
ln -sfn "$to" /opt/claudius/current
cp "$to"/online/deploy/debian/claudius-world.service "$to"/online/deploy/debian/claudius-backup.service \
    "$to"/online/deploy/debian/claudius-backup.timer /etc/systemd/system/
systemctl daemon-reload
systemctl enable -q --now claudius-world claudius-backup.timer

for _ in $(seq 60); do
    if curl -fsS -m 2 http://127.0.0.1:29080/healthz > /dev/null 2>&1; then
        echo "$version is open"
        exit 0
    fi
    sleep 1
done
journalctl -u claudius-world -n 20 --no-pager
exit 1
