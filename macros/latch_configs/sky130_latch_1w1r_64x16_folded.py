"""
A wide, shallow array made narrower and taller: each word is folded over two
rows, and the macro is turned so the write data pins face west.
"""
word_size = 64  # Bits
num_words = 16
num_r_ports = 1

rows_per_word = 2
rotate = "cw"

from sky130_latch_common import *
output_name = output_name + "_folded"
output_path = "macro/" + output_name
