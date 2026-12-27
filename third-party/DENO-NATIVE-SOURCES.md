# Deno 原生依赖来源

Deno 2.9.8 的 Cargo.lock 锁定 Rusty V8 150.4.0。
Rusty V8 固定提交为 `5c15a6995c9bb4bacd3e341b59fff32c909c80bf`。
下表来自该提交的 Git 子模块树。
V8 主许可已归档，其余组件的固定版本原文尚待补齐。
本轮访问 Chromium Git 服务时发生 TLS 连接失败。

| 子模块 | 固定提交 | 来源 |
|---|---|---|
| V8 | `ac1e23989121713ca642f6650b34deff7b686896` | https://github.com/denoland/v8 |
| ICU | `ee5f27adc28bd3f15b2c293f726d14d2e336cbd5` | https://chromium.googlesource.com/chromium/deps/icu.git |
| Abseil | `d16e32215c3ab90ba57c2e904a5344d85c7353e4` | https://chromium.googlesource.com/chromium/src/third_party/abseil-cpp.git |
| FP16 | `3d2de1816307bac63c16a297e8c4dc501b4076df` | https://github.com/Maratyszcza/FP16.git |
| libc++ | `5abc7f839700f0f17338434e1c1c6a8c87c00c11` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libcxx.git |
| libc++abi | `8f11bb1d4438d0239d0dfc1bd9456a9f31629dda` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libcxxabi.git |
| libunwind | `d6c7a21e978f0adaa43accaad53bc64f0b64f6ec` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libunwind.git |
| LLVM libc | `9309c117ebae84dd2f9df1ef99de4782162527d5` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libc.git |
| fast_float | `05087a303dad9c98768b33c829d398223a649bc6` | https://chromium.googlesource.com/external/github.com/fastfloat/fast_float.git |
| simdutf | `f7356eed293f8208c40b3c1b344a50bd70971983` | https://chromium.googlesource.com/chromium/src/third_party/simdutf |
| Highway | `2607d3b5b0113992fe84d3848859eae13b3b52c1` | https://chromium.googlesource.com/external/github.com/google/highway.git |
| PartitionAlloc | `ff3b8b885b8374cbd3902642d94dc737bda93d5d` | https://chromium.googlesource.com/chromium/src/base/allocator/partition_allocator.git |
| Dragonbox | `beeeef91cf6fef89a4d4ba5e95d47ca64ccb3a44` | https://chromium.googlesource.com/external/github.com/jk-jeon/dragonbox.git |

完整 Rust crate 清单可从 Deno 固定版本 Cargo.lock 重建。
公开分发核对还应匹配官方二进制的实际启用特性。[Cargo.lock](https://github.com/denoland/deno/blob/v2.9.8/Cargo.lock)

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
