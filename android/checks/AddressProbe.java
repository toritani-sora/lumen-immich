package jp.lumenstudio.mobile;

/** Runs on the build JDK without starting Android or making any network requests. */
public final class AddressProbe {
    private static final String PIN = "a7".repeat(32);
    private static final String CODE = "04".repeat(16);

    private static Server parse(String host, String port) throws Exception {
        return new Server.Invite(Server.PREFIX + host + "~" + port + "~" + PIN + "~" + CODE).address;
    }

    private static void verify(Server original, String host, String port, boolean allowed) throws Exception {
        String endpoint = host + ":" + port;
        for (boolean relocate : new boolean[]{false, true}) {
            Server parsed;
            try {
                parsed = relocate ? original.relocate(endpoint) : parse(host, port);
            } catch (IllegalArgumentException e) {
                if (!allowed) continue;
                throw new AssertionError("Rejected valid endpoint " + endpoint, e);
            }
            if (!allowed || !endpoint.equals(parsed.endpoint()) || !PIN.equals(parsed.fingerprint)) {
                throw new AssertionError("Unexpected endpoint or pin for " + endpoint);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        Server original = parse("192.168.1.2", "47640");
        for (int b = 0; b < 256; b++) {
            verify(original, "100." + b + ".12.34", "47640", b >= 64 && b <= 127);
        }
        for (String host : new String[]{"100.64.0.0", "100.127.255.255", "100.99.255.255", "100.100.1.0",
                "100.100.99.255", "100.100.101.0", "100.115.91.255", "100.115.94.0",
                "100.101.102.102", "100.101.102.104", "10.0.2.2", "172.16.0.1", "172.31.255.254",
                "192.168.1.2", "127.0.0.1"}) {
            verify(original, host, "1024", true);
            verify(original, host, "65535", true);
        }
        for (String host : new String[]{"100.100.0.0", "100.100.0.255", "100.100.100.0",
                "100.100.100.100", "100.100.100.255", "100.115.92.0", "100.115.92.255",
                "100.115.93.0", "100.115.93.255", "100.101.102.103", "100.63.255.255", "100.128.0.0",
                "100.064.1.2", "100.127.0.256", "100.77.1.-1", "100.77.01.1", "100.77.1.",
                "100.77.1", "100.77.1.2.3", "100.77.1.2%00", "100.77.1.2:47640", "100.77.1.2@x",
                "100.77.1.2/x", "100.77.1. 2", "100.77.1.2\n", "::1", "lumen.local", "1.1.1.1",
                "172.15.0.1", "172.32.0.1", "192.169.0.1", "127.0.0.2", "0.0.0.0", ""}) {
            verify(original, host, "47640", false);
        }
        for (String port : new String[]{"1023", "65536", "04764", "port", ""}) {
            verify(original, "100.80.1.2", port, false);
        }
        System.out.println("PASS Android invitation, relocation, certificate pin retention and IPv4 limits");
    }
}
