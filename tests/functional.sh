#!/usr/bin/env bash
# Simulates a compiled macro with Icarus Verilog against a reference memory:
# the behavioural model (NAME.v) and, when the PDK is found, the gate netlist
# of the layout (NAME.nl.v) with the sky130 cells' own Verilog.
#
#   tests/functional.sh MACRO_DIR [CYCLES]
set -e
dir="$(cd "$1" && pwd)"; cycles="${2:-4000}"
model=$(ls "$dir"/*.bb.v | head -n 1); name=$(basename "$model" .bb.v)
w=$(($(sed -n 's/.*input \[\([0-9]*\):0\] write_data;.*/\1/p' "$model") + 1))
a=$(($(sed -n 's/.*input \[\([0-9]*\):0\] write_addr;.*/\1/p' "$model") + 1))
r=$(grep -c 'output \[' "$model")
d=$(sed -n 's/^\/\/ Words: //p' "$dir/$name.v")
m=$(sed -n 's/^\/\/ Bits per write enable: //p' "$dir/$name.v"); be=""
if [ -n "$m" ]; then be=", .byte_enable(be)"; else m=$w; all=1; fi
sync=0; grep -q '(registered)' "$dir/$name.v" && sync=1
pdk=""
for p in "$OPENLATCH_PDK_ROOT" "$PDK_ROOT" "$HOME/.ciel" "$HOME"/.ciel/ciel/sky130/versions/*; do
  if [ -n "$p" ] && [ -f "$p/sky130A/libs.ref/sky130_fd_sc_hd/verilog/sky130_fd_sc_hd.v" ]; then pdk="$p/sky130A/libs.ref/sky130_fd_sc_hd/verilog"; break; fi
done
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
pins=""
for i in $(seq 0 $((r - 1))); do
  s=$i; [ "$r" = 1 ] && s=""
  pins="$pins, .read_addr$s(ra[$i*$a +: $a]), .read_data$s(rd[$i*$w +: $w])"
done
cat > "$tmp/tb.v" <<T
\`timescale 1ns / 1ps
module tb;
  reg clk = 0; always #50 clk = ~clk;
  reg we = 0; reg [$a-1:0] wa = 0; reg [$w-1:0] wd = 0; reg [$w/$m-1:0] be = 0; reg [$r*$a-1:0] ra = 0; wire [$r*$w-1:0] rd;
  $name dut (.clk(clk), .write_enable(we), .write_addr(wa), .write_data(wd)$be$pins);
  reg [$w-1:0] mem [0:$d-1]; reg known [0:$d-1];
  reg [$r*$w-1:0] q; reg [$r-1:0] qk = 0;
  integer i, n, errors = 0, checks = 0; reg [$a-1:0] ad; reg [$w-1:0] want, got; reg ok;
  initial begin
    for (i = 0; i < $d; i = i + 1) known[i] = 0;
    for (n = 0; n < $cycles; n = n + 1) begin
      @(posedge clk);
      // What a flop outside would sample at this edge.
      for (i = 0; i < $r; i = i + 1) begin
        ad = ra[i*$a +: $a]; got = rd[i*$w +: $w];
        if ($sync) begin ok = qk[i]; want = q[i*$w +: $w]; end
        else begin ok = known[ad]; want = mem[ad]; end
        if (ok) begin
          checks = checks + 1;
          if (got !== want) begin errors = errors + 1; if (errors < 10) \$display("FAIL cycle %0d port %0d word %0d: %h, want %h", n, i, ad, got, want); end
        end
        q[i*$w +: $w] = mem[ad]; qk[i] = known[ad];
      end
      if (we) begin
        // Whole words first, so every word is known before its parts change.
        for (i = 0; i < $w/$m; i = i + 1) if (be[i]) mem[wa][i*$m +: $m] = wd[i*$m +: $m];
        if (&be) known[wa] = 1;
      end
      // Inputs change just after the edge, as flop outputs do.
      #2;
      we = \$random; wd = {(($w+31)/32){\$random}}; be = n < $d || ${all:-0} ? ~0 : {(($w/$m+31)/32){\$random}};
      // Read the word just written often, to check write-then-read.
      for (i = 0; i < $r; i = i + 1) ra[i*$a +: $a] = (\$random & 3) == 0 ? wa : \$unsigned(\$random) % $d;
      wa = n < $d ? n : \$unsigned(\$random) % $d; if (n < $d) we = 1;
    end
    if (errors == 0 && checks > $cycles / 2) \$display("PASS %0d reads checked", checks); else \$display("FAILED %0d of %0d reads", errors, checks);
    \$finish(0);
  end
endmodule
T
check() { # what, files...
  local what="$1"; shift
  iverilog -g2005-sv -DFUNCTIONAL -DUNIT_DELAY='#1' -o "$tmp/sim" "$tmp/tb.v" "$@"
  local out; out=$(vvp "$tmp/sim"); echo "$name ($w x $d, $r read ports) $what: $out"
  case "$out" in PASS*) ;; *) exit 1 ;; esac
}
check model "$dir/$name.v"
if [ -n "$pdk" ]; then check gates "$dir/$name.nl.v" "$pdk/primitives.v" "$pdk/sky130_fd_sc_hd.v"; else echo "gates: skipped, no sky130A PDK found"; fi
