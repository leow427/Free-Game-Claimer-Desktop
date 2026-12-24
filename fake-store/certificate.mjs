// A certificate for the fake store, made anew for each round and kept in memory: only the test build accepts it, and
// nothing is installed. Node can sign one but has no function that writes one, hence the DER by hand.

import { generateKeyPairSync, sign } from "node:crypto";

function der(tag, ...parts) {
    const body = Buffer.concat(parts);
    const bytes = body.length < 128 ? [body.length] : body.length < 256 ? [0x81, body.length] : [0x82, body.length >> 8, body.length & 255];
    return Buffer.concat([Buffer.from([tag, ...bytes]), body]);
}

const sequence = (...parts) => der(0x30, ...parts);
const oid = (hex) => der(0x06, Buffer.from(hex, "hex"));
const time = (date) => der(0x17, Buffer.from(date.toISOString().replace(/^..|[-:T]|\.\d+/g, "")));

export function makeCertificate(host = "fake-store.test") {
    const { publicKey, privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
    const ecdsaWithSha256 = sequence(oid("2a8648ce3d040302"));
    const name = sequence(der(0x31, sequence(oid("550403"), der(0x0c, Buffer.from(host)))));
    const day = 24 * 60 * 60_000;
    const altNames = sequence(oid("551d11"), der(0x04, sequence(der(0x82, Buffer.from(host)))));
    const content = sequence(
        der(0xa0, der(0x02, Buffer.from([2]))),
        der(0x02, Buffer.from([1])),
        ecdsaWithSha256,
        name,
        sequence(time(new Date(Date.now() - day)), time(new Date(Date.now() + 30 * day))),
        name,
        publicKey.export({ type: "spki", format: "der" }),
        der(0xa3, sequence(altNames)),
    );
    const signature = der(0x03, Buffer.from([0]), sign("sha256", content, privateKey));
    const body = sequence(content, ecdsaWithSha256, signature).toString("base64").match(/.{1,64}/g).join("\n");
    return {
        cert: `-----BEGIN CERTIFICATE-----\n${body}\n-----END CERTIFICATE-----\n`,
        key: privateKey.export({ type: "pkcs8", format: "pem" }),
    };
}
