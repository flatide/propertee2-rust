import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.Charset;
import java.nio.charset.CodingErrorAction;

/**
 * Writes crates/propertee-core/src/value/encoding/tables.rs, the tables behind the file encodings
 * of spec v0.43.0 that are not computed (`value::encoding`), from the JDK that propertee2-java
 * runs on, and checks first that the rest of each encoding is what the Rust code computes:
 *
 * <ul>
 *   <li>EUC-KR is KS X 1001: two bytes of 0xA1–0xFE each, one table cell a character;</li>
 *   <li>CP949 (the JDK's x-windows-949, which propertee2-java takes for CP949) is EUC-KR without
 *       0xA2E8, the 8,822 Hangul syllables EUC-KR lacks in code point order on the lead bytes
 *       0x81–0xC6, and rows 0xC9 and 0xFE as U+E000–U+E0BB;</li>
 *   <li>windows-1252 is ISO-8859-1 but for 0x80–0x9F, which the table gives;</li>
 *   <li>US-ASCII and ISO-8859-1 are the identity on their ranges;</li>
 *   <li>every encoder is the inverse of its decoder, and no encoding holds a character outside
 *       the BMP.</li>
 * </ul>
 *
 * It also prints a checksum of every 1- and 2-byte input decoded and every BMP character encoded,
 * as the JDK does it, for each encoding; the tests of value::encoding compute the same from the
 * Rust code. Run from the repository root with the JDK of propertee2-java (25):
 *
 * <pre>java tools/encodings/GenTables.java &gt; crates/propertee-core/src/value/encoding/tables.rs</pre>
 */
public class GenTables {
    static final Charset EUC_KR = Charset.forName("EUC-KR");
    static final Charset MS949 = Charset.forName("x-windows-949");
    static final Charset W1252 = Charset.forName("windows-1252");
    static final Charset ASCII = Charset.forName("US-ASCII");
    static final Charset LATIN1 = Charset.forName("ISO-8859-1");

    /** The input decoded strictly: its UTF-16 units, or null when the JDK reports an error. */
    static char[] decode(Charset cs, byte... in) {
        try {
            CharBuffer out = cs.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT).decode(ByteBuffer.wrap(in));
            char[] chars = new char[out.remaining()];
            out.get(chars);
            return chars;
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    /** One character encoded strictly, or null. */
    static byte[] encode(Charset cs, char c) {
        try {
            ByteBuffer out = cs.newEncoder().onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT).encode(CharBuffer.wrap(new char[] {c}));
            byte[] bytes = new byte[out.remaining()];
            out.get(bytes);
            return bytes;
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    static void check(boolean ok, String what) {
        if (!ok) throw new IllegalStateException("not as expected: " + what);
    }

    /** One character, as the decoder gives it for these bytes, or -1. */
    static int one(Charset cs, byte... in) {
        char[] d = decode(cs, in);
        if (d == null) return -1;
        check(d.length == 1, "one character");
        return d[0];
    }

    static int pair(Charset cs, int b1, int b2) { return one(cs, new byte[] {(byte) b1, (byte) b2}); }

    public static void main(String[] args) {
        // KS X 1001 as the JDK's EUC-KR decodes it: leads 0xA1-0xFD, trails 0xA1-0xFE
        int[] ksx = new int[93 * 94];
        for (int lead = 0xA1; lead <= 0xFD; lead++) {
            for (int trail = 0xA1; trail <= 0xFE; trail++) {
                int c = pair(EUC_KR, lead, trail);
                ksx[(lead - 0xA1) * 94 + (trail - 0xA1)] = Math.max(c, 0);
                check(c != 0, "no NUL in KS X 1001");
            }
        }
        int[] w1252 = new int[32];
        for (int b = 0x80; b <= 0x9F; b++) w1252[b - 0x80] = Math.max(one(W1252, (byte) b), 0);

        // the Hangul syllables KS X 1001 lacks, in code point order
        boolean[] inKsx = new boolean[0x10000];
        for (int c : ksx) if (c != 0) inKsx[c] = true;
        int[] missing = new int[8822];
        int n = 0;
        for (int c = 0xAC00; c <= 0xD7A3; c++) if (!inKsx[c]) missing[n++] = c;
        check(n == 8822, "8,822 syllables beyond KS X 1001");

        // every 1- and 2-byte input of each encoding against what the Rust code computes
        for (int b = 0; b < 256; b++) {
            int asc = b < 0x80 ? b : -1, lat = b, win = b >= 0x80 && b <= 0x9F ? (w1252[b - 0x80] == 0 ? -1 : w1252[b - 0x80]) : b;
            check(one(ASCII, (byte) b) == asc, "US-ASCII " + b);
            check(one(LATIN1, (byte) b) == lat, "ISO-8859-1 " + b);
            check(one(W1252, (byte) b) == win, "windows-1252 " + b);
            check(one(EUC_KR, (byte) b) == asc, "EUC-KR single " + b);
            check(one(MS949, (byte) b) == asc, "CP949 single " + b);
        }
        for (int lead = 0x80; lead <= 0xFF; lead++) {
            for (int trail = 0; trail <= 0xFF; trail++) {
                int euc = lead >= 0xA1 && lead <= 0xFD && trail >= 0xA1 && trail <= 0xFE ? ksx[(lead - 0xA1) * 94 + (trail - 0xA1)] : 0;
                check(pair(EUC_KR, lead, trail) == (euc == 0 ? -1 : euc), String.format("EUC-KR %02X%02X", lead, trail));
                check(pair(MS949, lead, trail) == cp949(ksx, missing, lead, trail), String.format("CP949 %02X%02X", lead, trail));
            }
        }
        // encoders are the decoders' inverses; nothing outside the BMP
        for (Charset cs : new Charset[] {ASCII, LATIN1, W1252, EUC_KR, MS949}) {
            for (int c = 0; c < 0x10000; c++) {
                byte[] bytes = encode(cs, (char) c);
                if (Character.isSurrogate((char) c)) {
                    check(bytes == null, "a lone surrogate is not written");
                    continue;
                }
                if (bytes == null) continue;
                char[] back = decode(cs, bytes);
                check(back != null && back.length == 1 && back[0] == c, cs + " round trip " + c);
            }
            for (int b = 0; b < 256; b++) {
                char[] d = decode(cs, (byte) b);
                if (d != null) check(java.util.Arrays.equals(encode(cs, d[0]), new byte[] {(byte) b}), cs + " inverse " + b);
            }
            for (int lead = 0x80; lead <= 0xFF; lead++) {
                for (int trail = 0; trail <= 0xFF; trail++) {
                    if (one(cs, (byte) lead) >= 0) continue;   // a single-byte character, then another
                    char[] d = decode(cs, (byte) lead, (byte) trail);
                    if (d != null) check(java.util.Arrays.equals(encode(cs, d[0]), new byte[] {(byte) lead, (byte) trail}), cs + " inverse pair");
                }
            }
            check(encodeAll(cs, new String(Character.toChars(0x1F600))) == null, cs + " has no U+1F600");
        }

        StringBuilder out = new StringBuilder();
        out.append("//! The tables of the file encodings that are not computed (spec v0.43.0): KS X 1001 as EUC-KR\n");
        out.append("//! and CP949 read it, and windows-1252 where it is not ISO-8859-1. Taken from the JDK of\n");
        out.append("//! propertee2-java (").append(System.getProperty("java.vm.name")).append(' ')
                .append(System.getProperty("java.runtime.version")).append(").\n");
        out.append("//! GENERATED by `tools/encodings/GenTables.java` — do not edit.\n\n");
        out.append("/// The character of each KS X 1001 cell, `0` for none: lead bytes 0xA1–0xFD, then trail\n");
        out.append("/// bytes 0xA1–0xFE, 94 to a lead.\n");
        out.append("#[rustfmt::skip]\n");
        out.append("pub(super) static KS_X_1001: [u16; 93 * 94] = [\n");
        for (int row = 0; row < 93; row++) {
            out.append(String.format("    // 0x%02XA1\n", row + 0xA1));
            for (int i = 0; i < 94; i++) {
                if (i % 12 == 0) out.append("   ");
                out.append(String.format(" 0x%04X,", ksx[row * 94 + i]));
                if (i % 12 == 11 || i == 93) out.append('\n');
            }
        }
        out.append("];\n\n");
        out.append("/// windows-1252's characters for the bytes 0x80–0x9F, `0` for the five it leaves unassigned.\n");
        out.append("#[rustfmt::skip]\n");
        out.append("pub(super) static WINDOWS_1252: [u16; 32] = [\n");
        for (int i = 0; i < 32; i++) {
            if (i % 8 == 0) out.append("   ");
            out.append(String.format(" 0x%04X,", w1252[i]));
            if (i % 8 == 7) out.append('\n');
        }
        out.append("];\n\n");
        out.append("/// FNV-1a over every 1- and 2-byte input decoded and every BMP character encoded, as the JDK\n");
        out.append("/// does it (`value::encoding`'s tests compute the same from the Rust code).\n");
        out.append("#[cfg(test)]\n");
        out.append("pub(super) static JDK_CHECKSUMS: [(&str, u64); 5] = [\n");
        for (Object[] cs : new Object[][] {{"US-ASCII", ASCII}, {"ISO-8859-1", LATIN1}, {"windows-1252", W1252},
                {"EUC-KR", EUC_KR}, {"CP949", MS949}}) {
            out.append(String.format("    (\"%s\", 0x%016x),\n", cs[0], checksum((Charset) cs[1])));
        }
        out.append("];\n");
        System.out.print(out);
    }

    /** What the Rust code computes for CP949 (`value::encoding`), -1 for an error. */
    static int cp949(int[] ksx, int[] missing, int lead, int trail) {
        if (lead >= 0xA1 && trail >= 0xA1 && lead <= 0xFE && trail <= 0xFE) {
            if (lead == 0xC9 || lead == 0xFE) return 0xE000 + (lead == 0xFE ? 94 : 0) + trail - 0xA1;
            if (lead == 0xA2 && trail == 0xE8) return -1;
            int c = ksx[(lead - 0xA1) * 94 + (trail - 0xA1)];
            return c == 0 ? -1 : c;
        }
        int t = trail >= 0x41 && trail <= 0x5A ? trail - 0x41 : trail >= 0x61 && trail <= 0x7A ? trail - 0x61 + 26
                : trail >= 0x81 && trail <= 0xFE ? trail - 0x81 + 52 : -1;
        if (t < 0 || lead < 0x81 || lead > 0xC6 || (lead >= 0xA1 && t >= 84)) return -1;
        int index = lead < 0xA1 ? (lead - 0x81) * 178 + t : 32 * 178 + (lead - 0xA1) * 84 + t;
        return index < missing.length ? missing[index] : -1;
    }

    static byte[] encodeAll(Charset cs, String s) {
        try {
            ByteBuffer out = cs.newEncoder().onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT).encode(CharBuffer.wrap(s));
            return new byte[out.remaining()];
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    static long hash = 0xcbf29ce484222325L;

    static void feed(int b) {
        hash ^= b & 0xFF;
        hash *= 0x100000001b3L;
    }

    /**
     * FNV-1a 64 over: each single byte 0x00–0xFF, then each pair with a lead of 0x80–0xFF, decoded
     * — 1 and each UTF-16 unit big-endian, or 2 for an error — then each BMP character but the
     * surrogates encoded — 1 and its bytes, or 2.
     */
    static long checksum(Charset cs) {
        hash = 0xcbf29ce484222325L;
        for (int b = 0; b < 256; b++) units(decode(cs, (byte) b));
        for (int lead = 0x80; lead <= 0xFF; lead++) {
            for (int trail = 0; trail <= 0xFF; trail++) units(decode(cs, (byte) lead, (byte) trail));
        }
        for (int c = 0; c < 0x10000; c++) {
            if (Character.isSurrogate((char) c)) continue;
            byte[] bytes = encode(cs, (char) c);
            if (bytes == null) {
                feed(2);
            } else {
                feed(1);
                for (byte b : bytes) feed(b);
            }
        }
        return hash;
    }

    static void units(char[] d) {
        if (d == null) {
            feed(2);
            return;
        }
        feed(1);
        for (char c : d) {
            feed(c >> 8);
            feed(c);
        }
    }
}
