"""
A 32 x 32-bit register file: one write port, two combinational read ports.
"""
word_size = 32  # Bits
num_words = 32
num_r_ports = 2

from sky130_latch_common import *
