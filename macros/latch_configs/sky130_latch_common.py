# Include with
#   from sky130_latch_common import *
# after setting word_size, num_words and num_r_ports.

tech_name = "sky130"

# Sign-off corners: typical, slow and fast.
process_corners = ["TT", "SS", "FF"]
# The macro is timed at this period, ns.
clock_period = 10

output_name = "{tech_name}_latch_1w{num_r_ports}r_{word_size}x{num_words}".format(**locals())
output_path = "macro/{output_name}".format(**locals())
