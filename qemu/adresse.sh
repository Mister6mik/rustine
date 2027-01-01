#!/bin/sh
# Applique l'adresse obtenue par udhcpc, puis la dit au service Wi-Fi.
case $1 in
deconfig)
    ifconfig "$interface" 0.0.0.0
    : > /etc/resolv.conf
    wifi --adresse
    ;;
bound | renew)
    ifconfig "$interface" "$ip" netmask "${subnet:-255.255.255.0}" broadcast "${broadcast:-+}"
    while route del default dev "$interface" 2> /dev/null; do :; done
    for gateway in $router; do route add default gw "$gateway" dev "$interface" && break; done
    for server in $dns; do echo "nameserver $server"; done > /etc/resolv.conf
    wifi --adresse "$ip"
    ;;
esac
