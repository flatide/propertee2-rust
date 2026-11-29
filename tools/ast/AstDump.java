// Reference side of the parser diff (tools/ast/README.md): parses each input with the ANTLR
// parser shipped in propertee2.jar and prints either the parse tree (Trees.toStringTree with
// rule names) plus a pre-order positions dump, or the first syntax error. Without --trace the
// parse is the jar's own com.flatide.propertee2.Parsing.parse; with --trace the lexer and the
// parser are set up exactly like Parsing (a throwing listener on both), so that the parser's
// adaptivePredict calls can be recorded. The Rust side (the ignored test
// crates/propertee-core/tests/parser_dump_tool.rs) prints the identical format.
//
// Build: javac -cp propertee2.jar -d out AstDump.java
// Run:   java -cp propertee2.jar:out AstDump [--trace] [--checks HIDDEN IGNORED] [--id SOURCE_ID]
//            (FILE | @LISTFILE | --bundle B)...
//        (a bundle holds many inputs: repeated "@@ <name> <byte length>\n<bytes>\n", see gen_corpus.py;
//         HIDDEN and IGNORED are comma-separated keywords and function names, possibly empty)
//
// Output per input:
//   == <path>
//   tree <toStringTree>                       (success)
//   pos <rule@L:C[s,e) ...>                   (success; s/e are code-point indices, [] = no tokens)
//   load <L>:<C> <message>                    (success, --checks only: LoadChecks.firstViolation(root); "-" = none)
//   gate <L>:<C> <message>                    (success, --checks only: ... with the host restrictions)
//   scan <violation> | <violation> ...        (success, --checks only: Validator.validate, every violation)
//   error <L>:<C> eof=<bool> src=<sourceId>   (failure)
//   message <SyntaxException message>         (failure)
//   trace <dDECISION@TOKENINDEX=ALT ...>      (--trace only)

import com.flatide.propertee2.Parsing;
import com.flatide.propertee2.interp.LoadChecks;
import com.flatide.propertee2.interp.Validator;
import com.flatide.propertee2.parser.ProperTeeLexer;
import com.flatide.propertee2.parser.ProperTeeParser;
import com.flatide.propertee2.value.TeeError;
import org.antlr.v4.runtime.BaseErrorListener;
import org.antlr.v4.runtime.CharStreams;
import org.antlr.v4.runtime.CommonTokenStream;
import org.antlr.v4.runtime.ParserRuleContext;
import org.antlr.v4.runtime.RecognitionException;
import org.antlr.v4.runtime.Recognizer;
import org.antlr.v4.runtime.Token;
import org.antlr.v4.runtime.TokenStream;
import org.antlr.v4.runtime.atn.ParserATNSimulator;
import org.antlr.v4.runtime.atn.PredictionContextCache;
import org.antlr.v4.runtime.dfa.DFA;
import org.antlr.v4.runtime.tree.ParseTree;
import org.antlr.v4.runtime.tree.Trees;

import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

public final class AstDump {

    /** Same as Parsing.SyntaxException's data. */
    static final class Failure extends RuntimeException {
        final boolean atEof;
        final String sourceId;
        final int line;
        final int col;

        Failure(String message, boolean atEof, String sourceId, int line, int col) {
            super(message);
            this.atEof = atEof;
            this.sourceId = sourceId;
            this.line = line;
            this.col = col;
        }
    }

    /** Same as Parsing.Throwing. */
    static final class Throwing extends BaseErrorListener {
        @Override
        public void syntaxError(Recognizer<?, ?> recognizer, Object offendingSymbol, int line,
                                int charPositionInLine, String msg, RecognitionException e) {
            boolean atEof = offendingSymbol instanceof Token t && t.getType() == Token.EOF;
            String sourceId = recognizer.getInputStream().getSourceName();
            // the column counts from 1 in the message (spec v0.37.0); the position keeps ANTLR's
            throw new Failure("syntax error at " + line + ":" + (charPositionInLine + 1) + " - " + msg,
                    atEof, sourceId, line, charPositionInLine);
        }
    }

    /** The host restrictions of --checks (null without it). */
    static Set<String> hidden;
    static Set<String> ignored;

    static Set<String> names(String csv) {
        Set<String> out = new LinkedHashSet<>();
        for (String n : csv.split(",")) {
            if (!n.isEmpty()) out.add(n);
        }
        return out;
    }

    public static void main(String[] args) throws Exception {
        boolean trace = false;
        String sourceId = "<memory>";
        List<String> files = new ArrayList<>();
        List<String> bundles = new ArrayList<>();
        for (int i = 0; i < args.length; i++) {
            String a = args[i];
            if (a.equals("--bundle")) {
                bundles.add(args[++i]);
            } else if (a.equals("--trace")) {
                trace = true;
            } else if (a.equals("--checks")) {
                hidden = names(args[++i]);
                ignored = names(args[++i]);
            } else if (a.equals("--id")) {
                sourceId = args[++i];
            } else if (a.startsWith("@")) {
                for (String l : Files.readAllLines(Path.of(a.substring(1)), StandardCharsets.UTF_8)) {
                    if (!l.isEmpty()) files.add(l);
                }
            } else {
                files.add(a);
            }
        }
        PrintStream out = new PrintStream(System.out, false, StandardCharsets.UTF_8);
        for (String f : files) {
            String source;
            try {
                source = Files.readString(Path.of(f), StandardCharsets.UTF_8);
            } catch (java.io.IOException e) {
                continue; // unreadable / not UTF-8: skipped on both sides
            }
            out.print("== " + f + "\n");
            try {
                out.print(dump(source, sourceId, trace));
            } catch (StackOverflowError e) {
                out.print("crash StackOverflowError\n"); // the reference has no answer here
            }
        }
        for (String b : bundles) {
            byte[] all = Files.readAllBytes(Path.of(b));
            int i = 0;
            while (i < all.length) {
                int nl = i;
                while (all[nl] != '\n') nl++;
                String header = new String(all, i, nl - i, StandardCharsets.UTF_8);
                int sp = header.lastIndexOf(' ');
                String name = header.substring(3, sp);
                int len = Integer.parseInt(header.substring(sp + 1));
                java.nio.ByteBuffer data = java.nio.ByteBuffer.wrap(all, nl + 1, len);
                i = nl + 1 + len + 1;
                String source;
                try {
                    source = StandardCharsets.UTF_8.newDecoder()
                            .onMalformedInput(java.nio.charset.CodingErrorAction.REPORT)
                            .onUnmappableCharacter(java.nio.charset.CodingErrorAction.REPORT)
                            .decode(data).toString();
                } catch (java.nio.charset.CharacterCodingException e) {
                    continue;
                }
                out.print("== " + name + "\n");
                try {
                    out.print(dump(source, sourceId, trace));
                } catch (StackOverflowError e) {
                    out.print("crash StackOverflowError\n");
                }
            }
        }
        out.flush();
    }

    static final List<String> RULE_NAMES = List.of(ProperTeeParser.ruleNames);

    static String dump(String source, String sourceId, boolean trace) {
        StringBuilder sb = new StringBuilder();
        if (!trace) {
            try {
                success(Parsing.parse(source, sourceId), sb);
            } catch (Parsing.SyntaxException e) {
                failure(e.line(), e.column(), e.atEof(), e.sourceId(), e.getMessage(), sb);
            }
            return sb.toString();
        }
        List<String> decisions = new ArrayList<>();
        ProperTeeLexer lexer = new ProperTeeLexer(CharStreams.fromString(source, sourceId));
        lexer.removeErrorListeners();
        lexer.addErrorListener(new Throwing());
        ProperTeeParser parser = new ProperTeeParser(new CommonTokenStream(lexer));
        parser.removeErrorListeners();
        parser.addErrorListener(new Throwing());
        DFA[] dfas = new DFA[parser.getATN().getNumberOfDecisions()];
        for (int i = 0; i < dfas.length; i++) dfas[i] = new DFA(parser.getATN().getDecisionState(i), i);
        parser.setInterpreter(new ParserATNSimulator(parser, parser.getATN(), dfas, new PredictionContextCache()) {
            @Override
            public int adaptivePredict(TokenStream input, int decision, ParserRuleContext outerContext) {
                int at = input.index();
                int alt = super.adaptivePredict(input, decision, outerContext);
                decisions.add("d" + decision + "@" + at + "=" + alt);
                return alt;
            }
        });
        try {
            success(parser.root(), sb);
        } catch (Failure e) {
            failure(e.line, e.col, e.atEof, e.sourceId, e.getMessage(), sb);
        }
        sb.append("trace ").append(String.join(" ", decisions)).append('\n');
        return sb.toString();
    }

    static void success(ProperTeeParser.RootContext root, StringBuilder sb) {
        sb.append("tree ").append(Trees.toStringTree(root, RULE_NAMES)).append('\n');
        StringBuilder pos = new StringBuilder();
        positions(root, pos);
        sb.append("pos").append(pos).append('\n');
        if (hidden == null) return;
        verdict("load", LoadChecks.firstViolation(root), sb);
        verdict("gate", LoadChecks.firstViolation(root, hidden, ignored), sb);
        sb.append("scan");
        String sep = " ";
        for (String v : Validator.validate(root, hidden, ignored)) {
            sb.append(sep).append(v);
            sep = " | ";
        }
        sb.append('\n');
    }

    /** A load-time refusal: the position as ANTLR counts it (the column from 0) and the message. */
    static void verdict(String label, TeeError refused, StringBuilder sb) {
        sb.append(label).append(' ');
        if (refused == null) {
            sb.append('-');
        } else {
            sb.append(refused.line()).append(':').append(refused.col()).append(' ').append(refused.getMessage());
        }
        sb.append('\n');
    }

    static void failure(int line, int col, boolean atEof, String sourceId, String message, StringBuilder sb) {
        sb.append("error ").append(line).append(':').append(col).append(" eof=").append(atEof)
                .append(" src=").append(sourceId).append('\n');
        sb.append("message ").append(message).append('\n');
    }

    static void positions(ParseTree t, StringBuilder sb) {
        if (!(t instanceof ParserRuleContext ctx)) return;
        Token start = ctx.getStart();
        Token stop = ctx.getStop();
        sb.append(' ').append(RULE_NAMES.get(ctx.getRuleIndex())).append('@')
                .append(start.getLine()).append(':').append(start.getCharPositionInLine());
        if (stop == null || stop.getTokenIndex() < start.getTokenIndex()) {
            sb.append("[]");
        } else {
            sb.append('[').append(start.getStartIndex()).append(',').append(stop.getStopIndex() + 1).append(')');
        }
        for (int i = 0; i < t.getChildCount(); i++) positions(t.getChild(i), sb);
    }
}
