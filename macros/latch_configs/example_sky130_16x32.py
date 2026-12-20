"""
The smallest useful config: 16 words of 32 bits, one write port and one
combinational read port.
"""
word_size = 32  # Bits
num_words = 16

tech_name = "sky130"
output_name = "example_sky130_16x32"
output_path = "macro/{}".format(output_name)
