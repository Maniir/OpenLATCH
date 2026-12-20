# Builds the macros in latch_configs/, as OpenRAM's macros/Makefile does:
#   make                          every config
#   make sky130_latch_1w2r_32x32  one
#   make OPENLATCH_OPTS="-n" ...  extra options for openlatch
MACRO_DIR := $(patsubst %/,%,$(dir $(abspath $(lastword $(MAKEFILE_LIST)))))
OPENLATCH ?= $(MACRO_DIR)/../target/release/openlatch
OPENLATCH_OPTS ?=

CONFIGS := $(filter-out %_common,$(basename $(notdir $(sort $(wildcard $(MACRO_DIR)/latch_configs/*.py)))))

all: $(CONFIGS)

configs:
	@echo "Latch array configurations:"
	@for c in $(CONFIGS); do echo " - $$c"; done

$(CONFIGS): %: %.ok

%.ok: latch_configs/%.py latch_configs/sky130_latch_common.py $(OPENLATCH)
	$(OPENLATCH) $(OPENLATCH_OPTS) -o $* -p $(MACRO_DIR)/$* $<
	@touch $@

$(OPENLATCH):
	cargo build --release --manifest-path $(MACRO_DIR)/../Cargo.toml

clean:
	rm -rf $(addprefix $(MACRO_DIR)/,$(CONFIGS)) $(addprefix $(MACRO_DIR)/,$(addsuffix .ok,$(CONFIGS)))

.PHONY: all configs clean $(CONFIGS)
