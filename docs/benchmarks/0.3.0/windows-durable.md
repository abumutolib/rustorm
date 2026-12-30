9 runs. As reported by the server:
- server_version = 16.15
- fsync = on
- synchronous_commit = on
- full_page_writes = on
- wal_sync_method = open_datasync
- shared_buffers = 128MB
- ssl = off

| Operation | Variant | Samples | P50 µs | P95 µs | P99 µs | Per s | P50 of the rounds | Allocations | P50 against the driver |
|---|---|---|---|---|---|---|---|---|---|
| read one row by key | postgres | 3600 | 121 | 198 | 272 | 7651 | 119–122 | 32 | × 1.00 |
| read one row by key | postgres, prepared | 3600 | 43 | 60 | 101 | 21899 | 42–44 | 11 | × 0.36 |
| read one row by key | rustorm sync, cache off | 3600 | 124 | 212 | 286 | 7486 | 122–132 | 88 | × 1.03 |
| read one row by key | rustorm sync, cache on | 3600 | 47 | 71 | 110 | 19826 | 46–47 | 67 | × 0.39 |
| read one row by key | tokio-postgres | 3600 | 163 | 222 | 275 | 5951 | 159–171 | 35 | × 1.00 |
| read one row by key | tokio-postgres, prepared | 3600 | 57 | 86 | 183 | 17099 | 51–60 | 11 | × 0.36 |
| read one row by key | rustorm async, cache off | 3600 | 166 | 220 | 264 | 5678 | 160–172 | 88 | × 1.02 |
| read one row by key | rustorm async, cache on | 3600 | 65 | 89 | 121 | 14476 | 61–69 | 67 | × 0.41 |
| read 10 rows by index | postgres | 3600 | 126 | 225 | 298 | 7253 | 125–128 | 54 | × 1.00 |
| read 10 rows by index | postgres, prepared | 3600 | 48 | 72 | 118 | 19517 | 48–49 | 33 | × 0.38 |
| read 10 rows by index | rustorm sync, cache off | 3600 | 132 | 225 | 299 | 7074 | 128–146 | 117 | × 1.04 |
| read 10 rows by index | rustorm sync, cache on | 3600 | 53 | 75 | 117 | 17932 | 52–53 | 96 | × 0.42 |
| read 10 rows by index | tokio-postgres | 3600 | 172 | 239 | 291 | 5518 | 166–177 | 57 | × 1.00 |
| read 10 rows by index | tokio-postgres, prepared | 3600 | 64 | 87 | 109 | 14894 | 61–67 | 33 | × 0.37 |
| read 10 rows by index | rustorm async, cache off | 3600 | 177 | 231 | 274 | 5362 | 170–185 | 117 | × 1.03 |
| read 10 rows by index | rustorm async, cache on | 3600 | 72 | 100 | 131 | 13171 | 68–79 | 96 | × 0.42 |
| read 1000 rows | postgres | 900 | 524 | 675 | 733 | 1841 | 521–573 | 2073 | × 1.00 |
| read 1000 rows | postgres, prepared | 900 | 440 | 514 | 601 | 2225 | 437–482 | 2053 | × 0.84 |
| read 1000 rows | rustorm sync, cache off | 900 | 540 | 680 | 756 | 1797 | 535–594 | 2134 | × 1.03 |
| read 1000 rows | rustorm sync, cache on | 900 | 455 | 529 | 598 | 2150 | 452–465 | 2114 | × 0.87 |
| read 1000 rows | tokio-postgres | 900 | 569 | 655 | 732 | 1731 | 558–580 | 2073 | × 1.00 |
| read 1000 rows | tokio-postgres, prepared | 900 | 460 | 531 | 597 | 2133 | 453–489 | 2053 | × 0.80 |
| read 1000 rows | rustorm async, cache off | 900 | 595 | 671 | 734 | 1670 | 581–612 | 2134 | × 1.05 |
| read 1000 rows | rustorm async, cache on | 900 | 476 | 544 | 635 | 2067 | 464–495 | 2114 | × 0.84 |
| insert | postgres | 900 | 191 | 321 | 385 | 4803 | 186–215 | 25 | × 1.00 |
| insert | postgres, prepared | 900 | 107 | 176 | 222 | 8603 | 105–109 | 9 | × 0.57 |
| insert | rustorm sync, cache off | 900 | 197 | 323 | 396 | 4771 | 192–233 | 74 | × 1.03 |
| insert | rustorm sync, cache on | 900 | 111 | 185 | 270 | 8249 | 109–113 | 58 | × 0.59 |
| insert | tokio-postgres | 900 | 245 | 320 | 381 | 3920 | 237–261 | 28 | × 1.00 |
| insert | tokio-postgres, prepared | 900 | 133 | 198 | 248 | 7145 | 122–156 | 9 | × 0.53 |
| insert | rustorm async, cache off | 900 | 258 | 336 | 372 | 3809 | 244–302 | 74 | × 1.04 |
| insert | rustorm async, cache on | 900 | 146 | 204 | 255 | 6589 | 128–155 | 58 | × 0.59 |
| update | postgres | 900 | 219 | 347 | 426 | 4240 | 215–223 | 25 | × 1.00 |
| update | postgres, prepared | 900 | 115 | 178 | 252 | 8266 | 113–146 | 9 | × 0.53 |
| update | rustorm sync, cache off | 900 | 227 | 347 | 420 | 4112 | 223–247 | 89 | × 1.03 |
| update | rustorm sync, cache on | 900 | 120 | 193 | 260 | 7593 | 119–124 | 73 | × 0.55 |
| update | tokio-postgres | 900 | 274 | 349 | 391 | 3528 | 269–293 | 28 | × 1.00 |
| update | tokio-postgres, prepared | 900 | 143 | 205 | 252 | 6796 | 129–176 | 9 | × 0.51 |
| update | rustorm async, cache off | 900 | 293 | 356 | 409 | 3344 | 284–305 | 89 | × 1.07 |
| update | rustorm async, cache on | 900 | 153 | 209 | 244 | 6413 | 137–173 | 73 | × 0.55 |
| update with row version | postgres | 900 | 214 | 327 | 434 | 4320 | 208–222 | 25 | × 1.00 |
| update with row version | postgres, prepared | 900 | 110 | 183 | 222 | 8392 | 108–127 | 9 | × 0.51 |
| update with row version | rustorm sync, cache off | 900 | 220 | 357 | 413 | 4276 | 215–297 | 88 | × 1.02 |
| update with row version | rustorm sync, cache on | 900 | 115 | 192 | 249 | 7935 | 114–116 | 72 | × 0.54 |
| update with row version | tokio-postgres | 900 | 266 | 357 | 446 | 3582 | 248–294 | 27 | × 1.00 |
| update with row version | tokio-postgres, prepared | 900 | 135 | 191 | 221 | 7016 | 123–142 | 9 | × 0.50 |
| update with row version | rustorm async, cache off | 900 | 277 | 352 | 391 | 3529 | 261–302 | 89 | × 1.07 |
| update with row version | rustorm async, cache on | 900 | 148 | 202 | 252 | 6597 | 136–162 | 72 | × 0.55 |
| transaction: lock row, update | postgres | 900 | 452 | 687 | 822 | 2069 | 442–528 | 73 | × 1.00 |
| transaction: lock row, update | postgres, prepared | 900 | 246 | 366 | 498 | 3808 | 244–264 | 36 | × 0.54 |
| transaction: lock row, update | rustorm sync, cache off | 900 | 488 | 715 | 853 | 1928 | 483–504 | 202 | × 1.09 |
| transaction: lock row, update | rustorm sync, cache on | 900 | 273 | 447 | 558 | 3377 | 268–340 | 165 | × 0.60 |
| transaction: lock row, update | tokio-postgres | 900 | 587 | 697 | 867 | 1673 | 574–607 | 73 | × 1.00 |
| transaction: lock row, update | tokio-postgres, prepared | 900 | 326 | 417 | 503 | 2917 | 301–346 | 36 | × 0.56 |
| transaction: lock row, update | rustorm async, cache off | 900 | 642 | 748 | 847 | 1530 | 621–662 | 202 | × 1.09 |
| transaction: lock row, update | rustorm async, cache on | 900 | 369 | 480 | 586 | 2613 | 348–399 | 165 | × 0.63 |
| atomic replacement (4 statements) | postgres | 900 | 594 | 864 | 1075 | 1604 | 586–633 | 96 | × 1.00 |
| atomic replacement (4 statements) | postgres, prepared | 900 | 310 | 518 | 647 | 3022 | 300–364 | 44 | × 0.52 |
| atomic replacement (4 statements) | rustorm sync, cache off | 900 | 630 | 939 | 1213 | 1497 | 620–658 | 276 | × 1.06 |
| atomic replacement (4 statements) | rustorm sync, cache on | 900 | 339 | 526 | 669 | 2771 | 329–382 | 224 | × 0.57 |
| atomic replacement (4 statements) | tokio-postgres | 900 | 754 | 923 | 1085 | 1294 | 741–810 | 99 | × 1.00 |
| atomic replacement (4 statements) | tokio-postgres, prepared | 900 | 420 | 535 | 657 | 2305 | 389–490 | 44 | × 0.57 |
| atomic replacement (4 statements) | rustorm async, cache off | 900 | 820 | 1009 | 1202 | 1198 | 797–888 | 276 | × 1.09 |
| atomic replacement (4 statements) | rustorm async, cache on | 900 | 459 | 602 | 702 | 2120 | 439–564 | 224 | × 0.60 |
| 64 callers, 8 connections: check out, read one | rustorm sync, cache off | 34560 | 5271 | 6693 | 38693 | 10741 | 5161–5636 | 107 |  |
| 64 callers, 8 connections: check out, read one | rustorm sync, cache on | 34560 | 3846 | 5582 | 26293 | 14327 | 3767–4149 | 86 |  |
| 64 callers, 8 connections: check out, read one | rustorm async, cache off | 34560 | 3731 | 4483 | 37237 | 14420 | 3673–3943 | 109 |  |
| 64 callers, 8 connections: check out, read one | rustorm async, cache on | 34560 | 2401 | 3186 | 37116 | 20244 | 2344–2467 | 87 |  |
| insert 1000 rows | rustorm sync, cache on | 180 | 3820 | 4414 | 5494 | 256 | 3674–3915 | 17048 |  |
| build SELECT, 4 conditions, not sent | rustorm sync, cache on | 45000 | 6 | 8 | 8 | 175132 | 6–7 | 121 |  |
| pool: check out, reset, return | rustorm sync | 3600 | 87 | 138 | 210 | 10688 | 86–89 | 16 |  |
| pool: check out, reset, return | rustorm async, pool of one | 3600 | 120 | 157 | 194 | 8044 | 114–128 | 20 |  |
| pool: check out, return | rustorm async (reset in background) | 3600 | 56 | 73 | 104 | 17383 | 55–57 | 20 |  |

128 cached statements with 1 to 128 conditions use 6017 KiB in the server process.
Errors: 0; any error would have stopped the program.
