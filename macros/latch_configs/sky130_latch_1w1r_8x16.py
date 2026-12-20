"""
16 words of 8 bits with a registered read port: a small FIFO's storage.
"""
word_size = 8  # Bits
num_words = 16
num_r_ports = 1

# Read data comes one cycle after the address.
sync_read = True

from sky130_latch_common import *
