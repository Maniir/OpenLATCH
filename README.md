# OpenLATCH

A latch-array memory compiler for the SKY130 PDK. You describe a
memory in a short config file or on the command line; it gives you a hard macro: GDS, LEF, Liberty timing models, Verilog,
SPICE and a datasheet, checked with Magic (DRC) and Netgen (LVS) and timed with
OpenROAD.

For [ASAP7](#asap7-netlists), OpenLATCH also generates a structural Verilog
netlist using 7.5-track RVT cells. Physical layout and timing reports in
this guide apply to SKY130.

It is to small memories what [OpenRAM](https://github.com/VLSIDA/OpenRAM) is to
large ones, and it is used the same way: Python-style config files, the same
option names, the same kinds of output file. There is no GUI.

```sh
openlatch macros/latch_configs/example_sky130_16x32.py
openlatch --word_size 32 --num_words 16 -o my_latch -p macro/my_latch
```

![A 16-word, 8-bit latch array with its parts labelled: the core of latches, the west strip of decoders and clock gates, the write data flip-flops, the address predecoders and clock buffers, and the read outputs](docs/images/anatomy.png)

*A finished macro: 16 words of 8 bits, made with [`dense = True`](#choosing-a-shape).
[How it works](#how-it-works) explains the parts.*

**Contents:**
[When to use it](#when-to-use-a-latch-array) ·
[Install](#install) ·
[Quick start](#quick-start) ·
[Command line](#command-line) ·
[Config files](#config-files) ·
[Output files](#output-files) ·
[The memory](#the-memory-pins-and-timing) ·
[Using a macro](#using-a-macro-in-a-chip) ·
[How it works](#how-it-works) ·
[Choosing a shape](#choosing-a-shape) ·
[Differences from OpenRAM](#differences-from-openram) ·
[Library](#using-openlatch-as-a-library) ·
[Tests](#tests) ·
[Troubleshooting](#troubleshooting)

## When to use a latch array

Between flip-flops and an SRAM there is a size, roughly 8 to 64 words, where
flip-flops take too much area and an SRAM's fixed overhead (sense amplifiers,
decoders, replica bit lines) does not pay off. A latch array keeps each bit in a
standard-cell latch, placed in a regular grid with tristate read lines.

- It is built only from `sky130_fd_sc_hd` standard cells, so it needs no special
  bit cell or special DRC rules.
- Any word size, and any number of words (not only powers of two).
- One write port and one or more read ports, combinational or registered.
- It takes about 24 to 35 µm² per bit from about 512 bits up with one read port.

For many kilobits in one port, an SRAM is smaller. For several write ports,
you need a different structure.

The example configs, as built (DRC and LVS clean):

| Config | Words x bits | Reads | Size, µm | µm² per bit | Slowest read, TT / SS | Run time |
|---|---|---|---|---|---|---|
| `sky130_latch_1w1r_8x16` | 16 x 8 | 1, registered | 101.66 x 65.28 | 51.8 | 0.85 / 1.74 ns after clk | 22 s |
| `example_sky130_16x32` | 16 x 32 | 1 | 287.96 x 62.56 | 35.2 | 1.92 / 4.01 ns | 32 s |
| `sky130_latch_1w1r_64x16_folded` | 16 x 64 | 1 | 116.96 x 287.96 | 32.9 | 2.48 / 5.07 ns | 35 s |
| `sky130_latch_1w2r_32x32` | 32 x 32 | 2 | 364.78 x 111.52 | 39.7 | 3.10 / 6.34 ns | 63 s |
| `sky130_latch_1w1r_16x128` | 128 x 16 | 1 | 307.74 x 198.56 | 29.8 | 4.73 / 9.25 ns | 63 s |

Reads are from `read_addr` to `read_data` at a load of about 0.04 pF (TT) and 0.06 pF
(SS). TT is 1.8 V, 25 °C; SS is 1.6 V, 100 °C.
Run times are with all five running at once on one PC.

## Install

### 1. The compiler

You need Rust 1.85 or newer (<https://rustup.rs>). OpenLATCH has no other
dependencies.

```sh
git clone https://github.com/maniir/OpenLATCH.git
cd OpenLATCH
cargo build --release          # target/release/openlatch
cargo install --path .         # optional: puts openlatch on your PATH
```

That is enough to lay a macro out and write every view except the GDS
(`--no_gds`).

### 2. The tools

The GDS, the checks and the real timing models come from outside tools:

| Tool | Used for |
|---|---|
| Magic | GDS, DRC, netlist extraction |
| Netgen | LVS |
| OpenROAD | Parasitic extraction and timing models |
| Python 3 | Collecting reports |

OpenLATCH looks for them in this order:

1. **On your `PATH`.**
2. **In LibreLane's Nix shell.** If a tool is missing and you have
   [LibreLane](https://github.com/librelane/librelane) cloned in `~/librelane`
   with Nix installed, OpenLATCH runs everything inside its shell. Set
   `LIBRELANE_HOME` if it is somewhere else, or `use_nix = False` in the config
   to turn this off.

### 3. The PDK

A `sky130A` folder with `sky130_fd_sc_hd`, as `ciel` (LibreLane's PDK manager)
or `volare` installs it. OpenLATCH looks in `$OPENLATCH_PDK_ROOT`, `~/.ciel`,
`~/.volare` and `$PDK_ROOT`, in that order. The variable names the folder that
*holds* `sky130A`.

### On Windows

`openlatch.exe` runs natively and runs the tools through WSL, in your default
distribution. Install the tools and the PDK inside WSL. `OPENLATCH_PDK_ROOT`,
`PDK_ROOT`, `LIBRELANE_HOME` and `OPENLATCH_TMP` are passed on as they are, so
give them WSL paths.

> **What has been tested:** the compiler as a Windows program, with Magic,
> Netgen and OpenROAD from LibreLane's Nix shell in WSL (Ubuntu 24.04). The code
> has a Linux path that runs the same scripts directly, but the compiler has not
> yet been built or run on Linux or macOS.

## Quick start

Write `my_latch.py`:

```python
word_size = 32       # Bits
num_words = 16
num_r_ports = 1

tech_name = "sky130"
output_name = "my_latch"
output_path = "macro/my_latch"
```

Build it:

```sh
openlatch my_latch.py
```

```text
Word size: 32
Words: 16
R/W ports: 0, R-only ports: 1, W-only ports: 1
Words per row: 1 (picked)
Corners: (TT, 1.8 V, 25 C), (SS, 1.6 V, 100 C), (FF, 1.95 V, -40 C)
** Placement and routing: 0.1 seconds
Macro: 287.96 x 62.56 um, 35.2 um2 per bit
Cells: 512 latches, 16 clock gates, 32 flops, 605 others
...
DRC: clean
LVS: clean
Timing at 10 ns: worst setup slack 4.080 ns, worst hold slack 5.061 ns
** End: 31.8 seconds
```

Everything is in `macro/my_latch/`. Open `my_latch.html` for the datasheet.

The same without a config file:

```sh
openlatch --word_size 32 --num_words 16 --output_name my_latch --output_path macro/my_latch
```

To try shapes quickly, leave the tools out. This takes well under a second for
small arrays and tells you the exact size:

```sh
openlatch --no_gds my_latch.py
```

The exit code is 0 only when the macro was built and every check that ran is
clean, so it works in a Makefile or CI.

### The example macros

`macros/` is laid out like OpenRAM's:

```sh
cd macros
make configs                                     # list them
make sky130_latch_1w2r_32x32                     # build one
make                                             # build all
make OPENLATCH_OPTS="-n" example_sky130_16x32    # pass options
```

## Command line

```text
openlatch [options] [config file]
```

Every [config option](#config-files) is also an option here, so a config file is
never required. Without one you need at least `--word_size` and `--num_words`.
With one, the options win over it:

```sh
# Everything on the command line
openlatch --word_size 16 --num_words 128 --words_per_row 2 --sync_read \
    --process_corners TT,SS --clock_period 8 -o regs -p macro/regs

# A config file with changes
openlatch my_latch.py --num_r_ports 2 -o my_latch_2r
```

How to write them:

| Kind of option | On the command line | In a config file |
|---|---|---|
| Number or text | `--num_words 16` or `--num_words=16` | `num_words = 16` |
| On or off | `--sync_read`, `--no_sync_read` | `sync_read = True`, `False` |
| List | `--process_corners TT,SS` | `process_corners = ["TT", "SS"]` |
| Exact corners | `--use_specified_corners TT:1.8:25,SS:1.6:-40` | `use_specified_corners = [("TT", 1.8, 25), ("SS", 1.6, -40)]` |
| Left to OpenLATCH | `--words_per_row auto` | `words_per_row = None` |

`--word-size` works as well as `--word_size`. If an option is given twice, the
last one counts. `openlatch -h` lists them all.

These have short or second names:

| Option | Same as |
|---|---|
| `-o`, `--output NAME` | `--output_name` |
| `-p`, `--outpath PATH` | `--output_path` |
| `-t`, `--tech NAME` | `--tech_name` |
| `-j`, `--threads N` | `--num_threads` |
| `-n`, `--nocheck` | `--no_check_lvsdrc`: no DRC or LVS |
| `-a`, `--analytical` | `--analytical_delay`: estimate the timing |
| `-c`, `--characterize` | `--no_analytical_delay`: characterize with OpenROAD (the default) |
| `--no_gds` | `--no_write_gds`: run no outside tools, so no GDS, no checks and estimated timing |
| `-k`, `--keeptemp` | `--keep_temp` |
| `-v`, `--verbose` | one more `--verbose_level`: show the tools' output too |
| `-h`, `--help`; `--version` | |

The log records the options given on the command line. Without a config file,
`NAME.py` in the output folder holds them as a config file, so the macro can be
built again from it.

One thing to know when you combine the two: a name the config file works out
itself, such as `output_name = "latch_{}".format(word_size)`, uses the file's
`word_size`, not the one on the command line. Give `-o` too.

## Config files

A config is a file of Python assignments. OpenLATCH reads it itself, without
running Python, and understands what OpenRAM configs use: strings, numbers,
`True`/`False`/`None`, lists and tuples, arithmetic, f-strings, `.format(...)`,
`.format(**locals())`, comments and docstrings, `import` lines (ignored) and
`from my_common import *` for a file beside it. Anything else, such as an `if`,
is an error with its line number, never skipped.

Relative output paths are relative to where you run the command.

### The memory

| Option | Default | Meaning |
|---|---|---|
| `word_size` | required | Bits per word |
| `num_words` | required | Words, from 2; need not be a power of two |
| `num_r_ports` | 1 | Read ports |
| `num_w_ports` | 1 | Must be 1 |
| `num_rw_ports` | 0 | Must be 0 |
| `sync_read` | `False` | Register the read data: it comes one cycle after the address |
| `write_size` | `None` | Bits per write enable, dividing `word_size`: adds a `byte_enable` pin per that many bits. `None` writes whole words |

### Its shape

These change the macro's outline, never its behaviour.

| Option | Default | Meaning |
|---|---|---|
| `words_per_row` | `None` | 1, 2, 4 or 8 words side by side in a row: wider and shorter. `None` picks the squarest |
| `rows_per_word` | 1 | 1, 2 or 4: each word folded over that many rows, narrower and taller. Not with `words_per_row` |
| `rotate` | `"none"` | `"cw"` or `"ccw"`: turn the finished macro a quarter |
| `pin_edge` | `"none"` | `"south"`, `"north"`, `"west"` or `"east"`: every pin on that one edge (see [One pin edge](#one-pin-edge)); not with `rotate` |
| `dense` | `False` | Try narrower strips and fewer rows around the core and keep the smallest layout that routes. Layout can take several times as long |
| `open_met4` | `False` | The LEF blocks met4 only where the macro has met4 (see [Using a macro](#using-a-macro-in-a-chip)) |

### Corners

| Option | Default | Meaning |
|---|---|---|
| `tech_name` | `"sky130"` | `sky130` or `asap7` (requires `netlist_only = True`) |
| `process_corners` | `["TT", "SS", "FF"]` | Which processes to time |
| `supply_voltages`, `temperatures` | sign-off corner of each process | Keep only the PDK's libraries at these voltages and temperatures |
| `nominal_corner_only` | `False` | Only TT, 1.8 V, 25 °C |
| `use_specified_corners` | none | An exact list, such as `[("TT", 1.8, 25), ("SS", 1.6, -40)]` |
| `clock_period` | 10 | Period, ns, the macro's inside is timed at |

Corners must be ones `sky130_fd_sc_hd` has a library for:

| Process | (Voltage, temperature), the default first |
|---|---|
| TT | (1.8, 25), (1.8, 100) |
| SS | (1.6, 100), (1.4, 100), (1.28, -40), (1.35, -40), (1.4, -40), (1.44, -40), (1.6, -40), (1.76, -40) |
| FF | (1.95, -40), (1.95, 100), (1.65, 100), (1.56, -40), (1.65, -40), (1.76, -40) |

### The run

| Option | Default | Meaning |
|---|---|---|
| `output_name` | `latch_<bits>_<words>_sky130` | Macro name; must be a Verilog name |
| `output_path` | `"."` | Output folder, made if missing |
| `check_lvsdrc` | `True` | Run DRC and LVS (`-n` turns it off) |
| `analytical_delay` | `False` | Estimated timing (`-a`) |
| `netlist_only` | `False` | `--netlist_only` |
| `write_gds` | `True` | `False` is `--no_gds` |
| `num_threads` | `None` | `-j` |
| `route_timeout` | 600 | Seconds the router may take before it gives up |
| `use_nix` | `True` | Use LibreLane's Nix shell for tools not on `PATH` |
| `keep_temp` | `False` | `-k` |
| `verbose_level` | 0 | `-v` is 1 |
| `print_banner` | `True` | The banner at the top of the log |
| `output_extended_config` | `False` | Also write `NAME_extended.py` with every option's value |

OpenRAM options for parts a latch array does not have, such as
`replica_bitcell` or `route_supplies`, are accepted and have no effect. Ones
that would change what the memory does (`num_banks`, `num_spare_rows`) are
errors. A name that looks like a misspelt option gets a
warning.

## ASAP7 netlists

Use a separate output directory for the ASAP7 views.

```sh
openlatch --tech asap7 --netlist_only --word_size 16 --num_words 32 \
  --num_r_ports 2 --write_size 8 -o tags -p out/asap7
```

Use `tags.nl.v` in a downstream ASIC flow with the
[OpenROAD ASAP7 platform](https://github.com/The-OpenROAD-Project/OpenROAD-flow-scripts/tree/master/flow/platforms/asap7)
and its RVT cell libraries. Use `tags.v` for behavioural simulation or
`tags.bb.v` as the black box. These three alternative module definitions
share the same signal ports. The simulation model optionally exposes `VDD`
and `VSS` under `USE_POWER_PINS`. The structural netlist uses implicit supplies.

The mapper registers incoming data and uses an integrated clock gate per
word and write lane. Each bit uses a high-transparent latch. Read ports
each have a decoder and balanced AND/OR logic. `--sync_read` adds output
flops. Only addresses below `num_words` are valid. The log reports the sum
of the 1x LEF cell areas before placement, clock buffering or routing.

The Rust entry point is `openlatch::asap7::map(&spec)`. The existing
`openlatch::build` entry point remains specific to SKY130. ASAP7 does not
produce LEF, GDS, Liberty, SPICE, DRC or LVS results. Omit physical shape
and timing corner options and use the host flow for those steps.

`cargo test --test asap7` checks masking and both read modes with Icarus
Verilog when installed, using zero-delay cell models. Verify the pin
directions and cell dimensions against your installed RVT LEF with

```sh
export OPENLATCH_ASAP7_LEF=/path/to/asap7/lef/asap7sc7p5t_28_R_1x_220121a.lef
cargo test --lib asap7_matches_lef -- --ignored
```

## Output files

The table describes SKY130 builds. See [ASAP7 netlists](#asap7-netlists)
for the logical views of that technology.

| File | What it is |
|---|---|
| `NAME.gds` | The layout |
| `NAME.lef` | Abstract for place and route: size, pins, blockages |
| `NAME_TT_1p8V_25C.lib`, ... | Liberty timing model, one per corner |
| `NAME.v` | Behavioural Verilog model, for simulation |
| `NAME.bb.v` | Black box, for synthesis |
| `NAME.nl.v` | Gate netlist of the layout |
| `NAME.pnl.v` | The same with power pins |
| `NAME.sp` | SPICE netlist the layout was made from |
| `NAME.ext.sp` | SPICE netlist Magic extracted from the layout |
| `NAME.def` | The placed and routed design |
| `NAME.html` | Datasheet |
| `NAME.json` | Area, cell count, DRC and LVS errors, slacks, with LibreLane's metric names |
| `NAME.reports/` | Magic's DRC report and Netgen's LVS report |
| `NAME.log` | Everything the run printed |
| `NAME.py` | A copy of the config file, or the command-line options as one |

## The memory: pins and timing

| Pin | Direction | Bits | Edge | |
|---|---|---|---|---|
| `clk` | in | 1 | west | Rising edge |
| `write_enable` | in | 1 | west | Active high |
| `write_addr` | in | log2(words) | west | |
| `write_data` | in | word size | south | |
| `byte_enable` | in | word size / `write_size` | south | Only with `write_size` |
| `read_addr` | in | log2(words) | west | |
| `read_data` | out | word size | north | |
| `VPWR`, `VGND` | inout | 1 | met4 straps, south to north | |

With more than one read port the read pins are numbered: `read_addr0`,
`read_data0`, `read_addr1`, ... `rotate = "cw"` moves west pins to the north
edge, south to west and north to east; `"ccw"` moves west to south, south to
east and north to west.

### One pin edge

`pin_edge = "south"` (or `--pin_edge south`) puts every pin on the south
edge: clock, write enable and addresses at the west end, then each bit's write
data and read data side by side at its column. The macro can then be placed
against the edge of its parent block with every pin facing the logic it
serves.

![The same 16-word, 8-bit array three ways, all with dense = True: with the default pin edges, read data north, write data south and the controls west; with pin_edge = "south", where the read outputs sit beside the write flops and every pin is on the south edge; and with pin_edge = "west", the same layout turned](docs/images/pinedge.png)

```sh
openlatch --word_size 8 --num_words 16 --pin_edge south -o my_latch
```

or in a config file:

```python
word_size = 8
num_words = 16
pin_edge = "south"
```

The read muxes, output inverters and read flops move from the north strip down
beside the write data flops, and the bit lines run down to them. The macro
keeps its size: the rows that held the read logic in the north move to the
south. With `dense`, as in the picture, the two layouts are searched separately
and can differ slightly.

`"north"` is that layout mirrored top to bottom. `"west"` is it turned a
quarter clockwise and `"east"` counterclockwise, so `pin_edge` does not go
with `rotate`. Turned, nothing may cross the power rows on met4, and at four
words per row the west strip has no room left to route: use fewer words per
row with `"west"` and `"east"`, or `"south"` and `"north"`.

To the logic around it the array behaves like a flip-flop memory:

```text
clk                       ___/‾‾‾\___/‾‾‾\___/‾‾‾
write_enable              ‾‾‾‾\___________________
write_addr, write_data    5, D |-------------------
read_addr                 5  (the same word all along)
read_data                 old  | D                     combinational
read_data                  ?   | old   | D             sync_read = True
```

- **Write.** `write_enable`, `write_addr` and `write_data` are sampled at a
  rising clock edge. The word reads back from the next cycle on.
- **Write enables.** With `write_size`, bit *i* of `byte_enable` lets a write
  change group *i* of the word's bits; the other groups keep their value. It is
  sampled with `write_enable`, which must be high too.
- **Read.** Combinational: `read_data` follows `read_addr`. With `sync_read`
  the data is registered at the rising edge.
- **Reading the word being written** gives the old word at that clock edge.
- **Out-of-range addresses**, when the number of words is not a power of two,
  are harmless: a write changes nothing and a read gives undefined but driven
  data.
- **No reset.** The contents are unknown at power-up. Keep valid bits in
  flip-flops outside.

The Verilog model shows all of this with no delays. Under Verilator (which
defines `VERILATOR`) each word is simulated as flip-flops, with the same
behaviour at every clock edge.

## Using a macro in a chip

With LibreLane, list the files in the `MACROS` section of your config:

```yaml
MACROS:
  my_latch:
    gds: [dir::macro/my_latch/my_latch.gds]
    lef: [dir::macro/my_latch/my_latch.lef]
    nl:  [dir::macro/my_latch/my_latch.nl.v]
    lib:
      "*_tt_025C_1v80": [dir::macro/my_latch/my_latch_TT_1p8V_25C.lib]
      "*_ss_100C_1v60": [dir::macro/my_latch/my_latch_SS_1p6V_100C.lib]
      "*_ff_n40C_1v95": [dir::macro/my_latch/my_latch_FF_1p95V_-40C.lib]
    instances:
      u_mem:
        location: [100, 100]
        orientation: N
```

- **Power.** The `VPWR` and `VGND` pins are vertical met4 straps. A met5 grid
  running across them connects with vias. For a rotated macro the straps still
  run south to north. Do not turn the macro a quarter in the floorplan; use
  `rotate`, which keeps the straps vertical.
- **Routing over it.** met5 is free. The LEF blocks all of met4 apart from the
  power pins, unless `open_met4 = True`: then it blocks only the macro's own
  met4 wires, and the chip can route between the straps. The timing models do not
  include coupling to wires of the chip above.
- **Clock.** The timing models carry the macro's clock delay in its setup, hold
  and clock-to-output arcs. They leave out `clock_tree_path` arcs on purpose: with
  them, clock tree synthesis above delays every flop around the macro to match it.
- **Simulation** uses `NAME.v`; gate-level simulation uses `NAME.nl.v` with the
  PDK's cell models.

## How it works

OpenLATCH places every cell and draws every wire itself. Outside tools are only
used to write the GDS and to judge the result.

### The grid

The picture at the top of this page shows the parts. Up close, this is one bit of
two neighbouring words:

![Two tiles of the grid. Left, the cells: a dlxtp_1 latch and an einvn_0 tristate inverter per bit. Right, the wires over them: write data and bit line running vertically on met2, gated clock and read select running horizontally on met3](docs/images/tile.png)

- **A bit** is one tile: a `dlxtp_1` latch and, for each read port, an `einvn_0`
  tristate inverter beside it.
- **A row** is a word. Its clock-gate output and one read select per port run
  along it on met3 (and met1 when a row needs more than four lines).
- **A column** is one bit of every word. It has a vertical met2 line for the
  write data and a vertical met2 bit line per read port. The selected word's
  tristate inverters drive the bit lines.
- **West strip:** each word's write decode gate, clock gate (`dlclkp`) and read
  select drivers.
- **South strip:** one flip-flop per bit for the write data, the address
  predecoders and the clock buffers. With `dense`, predecoders and clock buffers
  go wherever there is room around the core.
- **North strip:** inverters that drive `read_data`, muxes when a bit has more
  than one bit line, and the flops of `sync_read`.

When the number of rows is not a power of two, an extra row that is never
written drives the bit lines for the unused addresses, so none of them floats.

### How a write works

Latches are transparent while open, so the data must stay still until they
close. That is what the south flops are for:

1. During the cycle the address is decoded. Each word's clock gate takes in its
   enable while the clock is low.
2. At the rising edge the flops capture `write_data`, and the clock gate of the
   addressed word opens. All other words get no clock at all.
3. During the high half of the clock the word's latches follow the flops.
4. At the falling edge the latches close. The flops do not change until the next
   rising edge, half a cycle later, which is the hold margin.

With `write_size`, each word has a second clock gate per group of bits, in the
core at the group's west end. It passes the word's clock on only when the
group's enable is set. A latch in the south strip, open while the clock is low,
holds the enable still while the word's clock is high.

So one row of flip-flops serves every word, and each bit costs a latch instead
of a flip-flop.

Timing tools report the latch inputs at a setup slack of 0 because latches
borrow time. OpenLATCH instead reports how much borrowing is left over, as part
of the worst setup slack.

### Other shapes

![Eight arrays at the same scale, all with dense = True: 16 x 64 bits flat and folded, two read ports, 128 words with two per row, 16 x 32 plain, with byte enables and turned, and 256 words in two segments](docs/images/shapes.png)

- **`words_per_row`** interleaves words by bit: with 2, columns hold bit 0 of
  word 0, bit 0 of word 1, bit 1 of word 0, and so on. Each word keeps its own
  clock gate. A mux in the north strip picks the word by the low address bits.
- **`rows_per_word`** cuts each word into 2 or 4 slices, in banks stacked over
  each other with an empty routing row between. It makes wide, shallow arrays
  squarer.
- **Segments.** A bit line spans at most 64 rows. Deeper arrays are cut
  automatically into 2, 4 or 8 stacked segments with their own bit lines, and a
  mux picks the segment by the high address bits.
- **`write_size`** adds the second clock gates, one column of them at the west
  end of each group of bits (yellow in the picture).
- **`rotate`** turns the finished layout, then redraws the power straps
  vertically.
- **`pin_edge`** moves the read logic south and every pin to the south edge,
  then mirrors (north) or turns (west, east) the layout.

### Routing

The grid's own wires (row lines, data lines, bit lines) are drawn by
construction. A negotiated-congestion router (PathFinder) on met2 to met4
connects everything else: decoders, clock gates, clock tree, muxes and pins. If
a shape does not route, the strips around the core grow and it tries again, up
to three times. If that fails or `route_timeout` runs out, you get an error that
names the net.

![The same 16 x 8 macro with all its metals, labelled: met4 power straps, met3 power buses and row lines, met2 column lines and the routed area in the west](docs/images/wiring.png)

### Power

met1 rails run along the rows, as in any standard-cell block. met2 stripes in
the well-tap columns tie them together. Two met3 buses, near the south and north
edges, collect the stripes, and met4 straps from south to north are the macro's
power pins.

### Checks

| Step | Tool | Notes |
|---|---|---|
| DRC | Magic, full rules | In horizontal stripes of about 60 µm, each read with a halo and run side by side |
| GDS, extraction | Magic | |
| LVS | Netgen | Extracted layout against the generated netlist |
| Parasitics | OpenROAD (OpenRCX) | Nominal corner rules |
| Timing | OpenROAD (OpenSTA) | With the clock as laid out, not ideal |
| Timing models | OpenROAD | One run per corner, `write_timing_model` |

With `-a`, `--no_gds` or `--netlist_only` the `.lib` files are estimates from the
number of rows, words and bits. They are for planning only: setup is
pessimistic, but hold can come out slightly shorter than the real value. Do not
sign off with them. The datasheet says which kind you have.

The timing covers setup, hold and delays. There are no power tables in the
models, and no SPICE simulation is run.

### The pictures

The layouts in this README are drawn from OpenLATCH's GDS files and labelled
afterwards. They use `dense = True`, apart from the close-up of two tiles, which
are the same either way, and the plain half of the `dense` comparison. All of
them passed DRC and LVS. Colours: green diffusion, red gates,
light blue local interconnect, blue met1, purple met2, teal met3, orange met4.

### The source

| File | Job |
|---|---|
| `src/main.rs`, `src/cli.rs` | Command line |
| `src/config.rs`, `src/options.rs` | Config files; every option, default and corner |
| `src/compiler.rs` | One run, from options to output files |
| `src/array.rs` | The array: shape, placement, grid wiring, netlist, power |
| `src/router.rs` | The router |
| `src/cells.rs` | The standard cells used: sizes and pin positions |
| `src/layout.rs` | Shapes, and the DEF, LEF, Verilog and SPICE writers |
| `src/verilog.rs`, `src/liberty.rs`, `src/datasheet.rs` | Model, estimates, datasheet |
| `src/job.rs`, `src/check.sh` | The job for Magic, Netgen and OpenROAD |
| `src/verify.rs` | Finds the tools (`PATH`, Nix, WSL) and runs the job |

## Choosing a shape

Run with `--no_gds` to see a size, then change one option at a time.

- **Too wide and flat** (wide words, few words): `rows_per_word = 2` or `4`.
- **Too tall and narrow** (many words): `words_per_row = 2` or `4`.
- **Too large:** `dense = True`. Layout only, one read port unless noted:

  | Array | Usual, µm | `dense`, µm | Smaller by |
  |---|---|---|---|
  | 16 x 8, `sync_read` | 101.66 x 65.28 | 90.16 x 62.56 | 15 % |
  | 16 x 32 | 287.96 x 62.56 | 273.70 x 59.84 | 9 % |
  | 32 x 32, 2 read ports | 364.78 x 111.52 | 351.90 x 103.36 | 11 % |
  | 64 x 32 | 299.00 x 198.56 | 273.70 x 190.40 | 12 % |
  | 48 x 64 | 541.88 x 157.76 | 527.16 x 149.60 | 8 % |

  ![The same 64 x 32 array with and without dense, at the same scale: the core of latches is identical, and the strip of decoders beside it is about half as wide](docs/images/dense.png)

  Read delay stays practically the same. The search is bounded by
  `route_timeout`; running out of time is an error, so the same options always
  give the same layout.
- **Pins on the wrong sides, or the wrong way round for the slot:** `rotate`.
- **Against a wall, all pins facing in:** `pin_edge`.
- **Reads too slow:** `sync_read = True`, or fewer rows. Delay grows with the
  rows and with the width, because the select line crosses the whole row.

Limits:

| | |
|---|---|
| Rows (`num_words / words_per_row`) | 2 to 512 |
| `num_words` with `rows_per_word` above 1 | 2 to 64 |
| `words_per_row` + `num_r_ports` (or 1 + `num_r_ports`) | at most 6 |
| With `write_size`: 2 x `words_per_row` + `num_r_ports` | at most 6 |
| `write_size` with `rows_per_word` above 1 | must divide the bits in each row |
| `rows_per_word` | every slice must get bits: a 6-bit word folds in 2, not 4 |

Arrays with 4 or more lines per row (`words_per_row` + `num_r_ports`) are crowded
and can take minutes to route.

## Differences from OpenRAM

What matches: the config format and option names, the short command-line flags, the
file names (`NAME_TT_1p8V_25C.lib`), the log, the datasheet, the copied config,
`macros/Makefile` and `macros/latch_configs/`.

What does not:

- **Command line.** Every option can be given there, and the config file can be
  left out. OpenRAM always needs one.
- **Ports.** One write port and separate read ports, never a shared read/write
  port. OpenRAM's default is one read/write port; the default here is one write
  and one read port.
- **Pin names.** `clk`, `write_enable` (active high), `write_addr`,
  `write_data`, `read_addr`, `read_data`, not OpenRAM's `clk0`, `csb0` (active
  low), `addr0`, `din0`, `dout0`. One clock serves every port.
- **Power pins** are `VPWR` and `VGND`, not `vccd1` and `vssd1`.
- **Reads** are combinational by default. `sync_read = True` is closer to an
  OpenRAM read.
- **Write masks** use OpenRAM's `write_size`, but the pin is `byte_enable`, not
  `wmask0`.
- **Characterization** uses extracted parasitics and static timing, not SPICE,
  and is on by default. OpenRAM defaults to the analytical model.
- **Hard macros** use `sky130_fd_sc_hd`. ASAP7 supports logical netlists.

## Using OpenLATCH as a library

The generator is a Rust crate with no dependencies, so another tool can embed it
and know a macro's exact size without writing a file:

```toml
[dependencies]
openlatch = { path = "../OpenLATCH" }
```

```rust
let spec = openlatch::Spec { sync_read: true, ..openlatch::Spec::new("tags", 24, 32) };
let built = openlatch::build(&spec, openlatch::ROUTE_TIMEOUT)?;
let (w, h) = built.die_um();
let lef = built.layout.lef(&built.edge_free);
let def = built.layout.def();
```

`openlatch::job::files` gives every input of the checking job, and
`openlatch::job::check_script` the script that runs it. A `job::Host` sets the
names that appear in them. The layout is deterministic: the same `Spec` always
gives the same bytes.

## Tests

```sh
cargo test --release
```

runs without outside tools: config parsing, options and corners, the command
line, and layouts of many shapes.

`tests/functional.sh` simulates a built macro in Icarus Verilog with random
writes and reads against a reference memory, first the model and then the
layout's gate netlist:

```sh
bash tests/functional.sh macros/example_sky130_16x32
```

The strongest test is a full run: DRC and LVS judge the real layout.

## Troubleshooting

| You see | Do this |
|---|---|
| `not found: magic ...` | Put the tools on `PATH`, install LibreLane with Nix, or use `--no_gds` |
| `no sky130A PDK found` | Set `OPENLATCH_PDK_ROOT` to the folder that holds `sky130A` |
| A net that does not route | Try another `words_per_row`, or raise `route_timeout` |
| `does not fit the tiler` | See the [limits](#choosing-a-shape) |
| `misses timing inside at clock_period` | Use a longer `clock_period`, `sync_read`, or fewer rows |
| DRC or LVS errors | These are bugs in OpenLATCH. Please open an issue with the config file and `NAME.reports/` |

`-k` keeps the job folder, with the scripts and logs of every tool, and prints
where it is.

## License

BSD 3-Clause; see [LICENSE](LICENSE).
