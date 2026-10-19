| scene | case | limiter / point | cap | mean ms | fps | stddev ms | p99 ms | max ms | 1% low fps | start-interval sd ms |
|---|---|---|---|---|---|---|---|---|---|---|
| fixed | vanilla-60 | vanilla / - | 60 | 16.664 | 60.0 | 2.142 | 21.56 | 26.09 | 43.9 | 0.411 |
| fixed | vanilla-120 | vanilla / - | 120 | 8.333 | 120.0 | 1.699 | 13.26 | 16.36 | 71.0 | 0.227 |
| fixed | vanilla-144 | vanilla / - | 144 | 6.952 | 143.8 | 1.577 | 12.03 | 14.03 | 78.5 | 0.349 |
| fixed | smooth-60 | smooth / before_input | 60 | 16.666 | 60.0 | 2.016 | 21.63 | 24.49 | 44.4 | 0.020 |
| fixed | smooth-120 | smooth / before_input | 120 | 8.349 | 119.8 | 2.237 | 14.85 | 24.11 | 59.4 | 0.486 |
| fixed | smooth-144 | smooth / before_input | 144 | 6.943 | 144.0 | 1.655 | 12.09 | 14.81 | 77.8 | 0.151 |
| fixed | smooth-bp-60 | smooth / before_present | 60 | 16.667 | 60.0 | 0.128 | 17.08 | 17.38 | 58.3 | 0.218 |
| fixed | smooth-bp-120 | smooth / before_present | 120 | 8.333 | 120.0 | 0.039 | 8.41 | 9.61 | 117.7 | 0.069 |
| fixed | smooth-bp-144 | smooth / before_present | 144 | 6.944 | 144.0 | 0.052 | 7.04 | 8.29 | 139.3 | 0.069 |
| fixed | smooth-after-144 | smooth / after_present | 144 | 6.943 | 144.0 | 1.453 | 11.64 | 13.33 | 81.3 | 0.073 |
| fixed | unlimited | smooth / before_input | unlimited | 1.734 | 576.8 | 1.077 | 6.00 | 8.73 | 145.5 | 1.078 |
| moving | vanilla-60 | vanilla / - | 60 | 16.667 | 60.0 | 1.802 | 22.15 | 27.61 | 42.0 | 0.234 |
| moving | vanilla-120 | vanilla / - | 120 | 8.335 | 120.0 | 1.699 | 13.31 | 15.48 | 70.9 | 0.235 |
| moving | vanilla-144 | vanilla / - | 144 | 6.953 | 143.8 | 1.558 | 11.59 | 17.91 | 77.0 | 0.288 |
| moving | smooth-60 | smooth / before_input | 60 | 16.668 | 60.0 | 1.586 | 20.99 | 24.84 | 45.5 | 0.021 |
| moving | smooth-120 | smooth / before_input | 120 | 8.336 | 120.0 | 2.171 | 14.96 | 19.91 | 61.6 | 0.373 |
| moving | smooth-144 | smooth / before_input | 144 | 6.946 | 144.0 | 1.511 | 11.56 | 20.34 | 76.6 | 0.197 |
| moving | smooth-bp-60 | smooth / before_present | 60 | 16.667 | 60.0 | 0.072 | 16.96 | 17.28 | 58.6 | 0.118 |
| moving | smooth-bp-120 | smooth / before_present | 120 | 8.333 | 120.0 | 0.135 | 8.47 | 13.10 | 113.4 | 0.221 |
| moving | smooth-bp-144 | smooth / before_present | 144 | 6.944 | 144.0 | 0.114 | 7.03 | 10.05 | 134.3 | 0.125 |
| moving | smooth-after-144 | smooth / after_present | 144 | 6.945 | 144.0 | 1.508 | 11.73 | 17.96 | 77.7 | 0.170 |
| moving | unlimited | smooth / before_input | unlimited | 1.426 | 701.1 | 1.006 | 5.52 | 14.22 | 142.2 | 1.008 |
