// Minimal, zero-delay models of the seven ASAP7 cell functions. This test
// exercises gate connectivity and cycle behaviour, not physical timing.
module DFFHQx4_ASAP7_75t_R(input CLK, D, output reg Q);
  always @(posedge CLK) Q <= D;
endmodule
module DHLx1_ASAP7_75t_R(input CLK, D, output reg Q);
  always @* if (CLK) Q <= D;
endmodule
module ICGx1_ASAP7_75t_R(input CLK, ENA, SE, output GCLK);
  reg held;
  always @* if (!CLK) held <= ENA | SE;
  assign GCLK = held & CLK;
endmodule
module TIELOx1_ASAP7_75t_R(output L); assign L = 0; endmodule
module AND2x2_ASAP7_75t_R(input A, B, output Y); assign Y = A & B; endmodule
module OR2x2_ASAP7_75t_R(input A, B, output Y); assign Y = A | B; endmodule
module INVx2_ASAP7_75t_R(input A, output Y); assign Y = ~A; endmodule

module tb;
  reg clk, we;
  reg [1:0] be;
  reg [2:0] wa, ra, rb;
  reg [7:0] wd;
  wire [7:0] q0, q1, r0, r1;
  gates dut(clk, we, wa, wd, be, ra, q0, rb, q1);
  reference refmem(clk, we, wa, wd, be, ra, r0, rb, r1);
  integer n;
  initial begin
    clk = 0;
    for (n = 0; n < 200; n = n + 1) begin
      // First initialise every word. Then include same-address reads and
      // writes, masked writes, disabled writes and changing both addresses.
      we = n < 5 || n % 7 != 0;
      be = n < 5 ? 3 : n % 4;
      wa = n % 5;
      wd = 17 + 59 * n;
      ra = n % 5;
      rb = (n * 3 + 1) % 5;
      #4;
      if (n > 5 && {q0,q1} !== {r0,r1}) $fatal(1, "before edge %d", n);
      clk = 1;
      #4;
      if (n > 5 && ($isunknown(q0) || $isunknown(q1) || {q0,q1} !== {r0,r1}))
        $fatal(1, "after edge %d: got %h %h expected %h %h", n, q0, q1, r0, r1);
      clk = 0;
      #2;
    end
    $display("PASS");
  end
endmodule
