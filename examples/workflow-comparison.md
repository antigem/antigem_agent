# B06 standalone workflow comparison

Linux x86_64, Rust 1.97.0, release profile, 28 December 2026. [Reproduction](../docs/workflows.md#reproduce-the-comparison) · [Evidence](../evidence.md#run-010)

These results compare fixed synthetic call plans. They cannot estimate the chance of a real model producing a valid program. Each program received identical task text, records and service behavior. In the parallel case, lookup numbers 1, 2 and 3 incurred the same scripted delays in every configuration. Native used separate model turns. Code and Hybrid scheduled a bounded batch of three. Hybrid used a direct simple read under both language policies.

## Launch observations

Eleven interleaved launches per executable, one ready thread. The other features were network, jobs, media and MCP. The harness measured time from process launch to replay readiness without creating a workflow. System load affects these numbers. The narrow spread between medians does not demonstrate an advantage for a larger build.

| Variant | Bytes | Ready µs min | Median | Max | Ready VmHWM median KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Native only | 13,952,712 | 962 | 1,444 | 2,380 | 4,416 |
| Structured | 14,531,400 | 870 | 1,322 | 2,013 | 4,260 |
| Structured and Rhai | 15,384,488 | 873 | 1,308 | 2,241 | 4,324 |

## Five rounds

The external observer sampled the optimized simulator's Linux VmHWM. The maximum observed peaks were 10,452 KiB for the corpus, 13,704 KiB for the real-file recovery case, 9,104 KiB for invalid programs and 5,704 KiB for the outer pressure harness. The pressure measurement inside its isolated worker is separate. Each corpus trial checked the exact result or required failure and the number of approved effects. The synthetic provider used zero transport retries. Separate tests repeated the same workflow ID after a partial edit, rejected it and verified one effect.

The table reports application body bytes over all requests. Local bytes are serialized service results before filtering. Input and output estimates divide serialized bytes by three and round up by message. Simulated µ means millionths of a synthetic USD charge at one unit per input token and two per output token. Actual spend was zero. Times include local processing and the configured synthetic service delays. They exclude any real provider latency.

| Task | Mode | Language | Model requests | Service calls | Writes | Denials | Model request bytes | Local bytes | Estimated input | Estimated output | Simulated µ | Median µs |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| read | code | structured | 2 | 1 | 0 | 0 | 2265 | 18 | 755 | 151 | 1057 | 1040 |
| read | code | rhai | 2 | 1 | 0 | 0 | 1934 | 18 | 645 | 131 | 907 | 1241 |
| read | hybrid | direct under structured | 2 | 1 | 0 | 0 | 2217 | 18 | 740 | 90 | 920 | 1077 |
| read | hybrid | direct under rhai | 2 | 1 | 0 | 0 | 1945 | 18 | 649 | 90 | 829 | 982 |
| read | native | direct | 2 | 1 | 0 | 0 | 1311 | 18 | 438 | 90 | 618 | 907 |
| filter | code | structured | 2 | 1 | 0 | 0 | 2391 | 26771 | 798 | 187 | 1172 | 6015 |
| filter | code | rhai | 2 | 1 | 0 | 0 | 2013 | 26771 | 672 | 152 | 976 | 6514 |
| filter | hybrid | structured | 2 | 1 | 0 | 0 | 2551 | 26771 | 851 | 187 | 1225 | 6853 |
| filter | hybrid | rhai | 2 | 1 | 0 | 0 | 2173 | 26771 | 725 | 152 | 1029 | 7650 |
| filter | native | direct | 2 | 1 | 0 | 0 | 30465 | 26771 | 10156 | 90 | 10336 | 9107 |
| parallel | code | structured | 2 | 3 | 0 | 0 | 2443 | 36 | 815 | 211 | 1237 | 5940 |
| parallel | code | rhai | 2 | 3 | 0 | 0 | 2069 | 36 | 690 | 177 | 1044 | 6126 |
| parallel | hybrid | structured | 2 | 3 | 0 | 0 | 2603 | 36 | 868 | 211 | 1290 | 5418 |
| parallel | hybrid | rhai | 2 | 3 | 0 | 0 | 2229 | 36 | 744 | 177 | 1098 | 6597 |
| parallel | native | direct | 4 | 3 | 0 | 0 | 3432 | 36 | 1145 | 216 | 1577 | 10973 |
| denial | code | structured | 2 | 1 | 1 | 1 | 2342 | 17 | 781 | 178 | 1137 | 1328 |
| denial | code | rhai | 2 | 1 | 1 | 1 | 1974 | 17 | 659 | 146 | 951 | 1696 |
| denial | hybrid | structured | 2 | 1 | 1 | 1 | 2502 | 17 | 835 | 178 | 1191 | 1908 |
| denial | hybrid | rhai | 2 | 1 | 1 | 1 | 2134 | 17 | 712 | 146 | 1004 | 1506 |
| denial | native | direct | 3 | 1 | 1 | 1 | 2287 | 17 | 764 | 158 | 1080 | 1129 |
| contradiction | code | structured | 2 | 2 | 0 | 0 | 2504 | 24 | 835 | 227 | 1289 | 6240 |
| contradiction | code | rhai | 2 | 2 | 0 | 0 | 2073 | 24 | 692 | 174 | 1040 | 6223 |
| contradiction | hybrid | structured | 2 | 2 | 0 | 0 | 2664 | 24 | 889 | 227 | 1343 | 6256 |
| contradiction | hybrid | rhai | 2 | 2 | 0 | 0 | 2233 | 24 | 745 | 174 | 1093 | 5660 |
| contradiction | native | direct | 3 | 2 | 0 | 0 | 2295 | 24 | 766 | 155 | 1076 | 8515 |

The simple read used the fewest model bytes in Native mode. Local filtering reduced data movement in the other modes. The permission-denial task kept the first confirmed write and refused the next one in every configuration. The contradictory workload produced a conflict in each workflow and the direct oracle verified both distinct replies. None of these measurements warrants changing the default for a real model.
