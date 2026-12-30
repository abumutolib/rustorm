#!/bin/sh
# A throwaway authority and a certificate for the host name `postgres-tls`, valid for a day.
set -eu
cd "$1"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 \
    -subj "/CN=Rustorm disposable test authority" -addext "keyUsage=critical,keyCertSign" \
    -keyout authority.key -out authority.crt
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
    -subj "/CN=postgres-tls" -keyout server.key -out server.csr
printf 'subjectAltName=DNS:postgres-tls\nextendedKeyUsage=serverAuth\n' > server.ext
openssl x509 -req -in server.csr -CA authority.crt -CAkey authority.key -CAcreateserial \
    -days 1 -extfile server.ext -out server.crt
rm authority.key server.csr server.ext
chmod 600 server.key
chown 70:70 server.key # `postgres` in the Alpine image
