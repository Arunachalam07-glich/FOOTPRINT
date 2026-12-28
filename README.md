# FOOTPRINT

### Know what your software costs you.



**A lightweight Windows resource intelligence, background auditing and intelligent memory management platform built in Rust.**

---

## What is FOOTPRINT?

Modern applications consume system resources even when you are not actively using them. Background services, scheduled tasks, automatic startup entries and hidden processes can gradually increase resource consumption without your knowledge.

FOOTPRINT is designed to make these activities visible, understandable and manageable.

Unlike traditional task managers and RAM cleaners, FOOTPRINT aims to explain not only **what** is consuming your resources, but also **why** it is running, **where** it came from and **how much** it costs your system over time.

> Your computer. Your resources. Your control.

## Why FOOTPRINT?

- Understand what installed software adds to your system.
- Discover unnecessary background resource consumption.
- Investigate unexplained memory usage.
- Detect potential memory leaks.
- Establish persistent application memory budgets.
- Control resource permissions.
- Make informed, reversible optimization decisions.

FOOTPRINT is not designed to blindly disable Windows components or artificially inflate available memory.

It is designed to make Windows resource management transparent.

## Core Features

### Background Footprint Auditor

Discover the hidden footprint of installed applications.

- Windows services and background processes.
- Scheduled tasks and automatic startup entries.
- Background update agents.
- Application publishers and executable information.
- Historical system snapshots.
- Confidence-based application attribution.
- System configuration change detection.

### Memory Guard

An intelligent, permission-based memory management engine.

- Configurable system memory targets.
- Individual application memory budgets.
- Persistent background resource policies.
- Temporary and permanent memory permissions.
- Adaptive memory management.
- Foreground application exceptions.
- Protected system processes.
- Proactive memory approval notifications.
- Emergency policy suspension.

Memory Guard aims to maintain a preferred memory budget for extended periods without unnecessarily interfering with essential Windows functionality.

System-wide memory targets are best-effort objectives rather than guaranteed physical memory ceilings.

### Memory Detective

Find out where your memory actually goes.

- Physical memory analysis.
- Private committed memory.
- Standby and cached memory.
- Memory compression.
- Paged and nonpaged kernel pools.
- Commit pressure detection.
- Potential application memory leaks.
- Potential driver memory leaks.
- Historical memory analysis.
- Exportable diagnostic reports.

### Installation Footprint

Understand what changes when you install new software.

- Before-and-after installation snapshots.
- Newly registered services.
- Newly created scheduled tasks.
- Automatic startup modifications.
- Background process detection.
- Installation footprint reports.
- Observed resource consumption.

### Resource Intelligence

Understand the long-term resource cost of applications.

- CPU usage and cumulative CPU time.
- Physical and committed memory.
- Disk activity.
- Network activity where supported.
- Background execution duration.
- Historical resource consumption.
- Application-level resource grouping.

### Safe Optimization

Take control without compromising system stability.

- Reversible startup management.
- Supported background application policies.
- User-approved optimization actions.
- Configuration backups.
- Optimization history.
- Restore functionality.
- Critical process protection.

### Power Detective

A planned diagnostic module for laptop users.

- Battery drain analysis.
- Sleep diagnostics.
- Unexpected system wake-ups.
- Modern Standby investigation.
- Power request monitoring.
- SleepStudy report interpretation.

## Memory Permission System

FOOTPRINT introduces configurable resource permissions for managed applications.

| Permission     | Description                                            |
| -------------- | ------------------------------------------------------ |
| Unrestricted   | Normal application memory allocation                   |
| Soft Budget    | Monitor usage against a preferred budget               |
| Adaptive       | Adjust supported policies based on system conditions   |
| Hard Limit     | Explicit commit limits for compatible applications     |
| Ask Permission | Request approval before increasing a configured budget |
| Idle Shutdown  | Gracefully close approved applications when idle       |
| Protected      | Excluded from resource restrictions                    |

When an application approaches its configured memory budget, FOOTPRINT can request permission to increase it.

Users can approve a temporary increase, permanently adjust the budget, retain the existing restriction or remove the policy.

Hard memory limits are optional and may affect application stability. Windows does not provide a universal mechanism to pause arbitrary memory allocations while waiting for user approval.

## Project Philosophy

**Performance without compromise.**

FOOTPRINT follows several fundamental principles:

- Real optimization, not misleading statistics.
- User control over automatic decisions.
- System stability before aggressive optimization.
- Transparent resource measurements.
- Privacy by design.
- Minimal resource consumption.
- Reversible changes wherever technically possible.

A tool designed to fight background bloat should never become background bloat itself.

## Technology Stack

| Component               | Technology             |
| ----------------------- | ---------------------- |
| Core language           | Rust                   |
| Native desktop UI       | Slint                  |
| Windows API integration | windows-rs             |
| Database                | SQLite / rusqlite      |
| Serialization           | Serde                  |
| System information      | sysinfo                |
| Performance monitoring  | PDH / ETW              |
| Background scheduling   | Windows Task Scheduler |
| Platform                | Windows x64            |

No Electron. No browser-based frontend. No mandatory cloud services.

## Planned Architecture

```text
FOOTPRINT/
├── Cargo.toml
├── crates/
│   ├── footprint-core/
│   ├── footprint-windows/
│   ├── footprint-audit/
│   ├── footprint-memory/
│   ├── footprint-guard/
│   ├── footprint-storage/
│   ├── footprint-power/
│   ├── footprint-ipc/
│   ├── footprint-cli/
│   ├── footprint-agent/
│   └── footprint-ui/
├── assets/
├── tests/
├── benchmarks/
├── docs/
├── installer/
└── README.md
```

The architecture separates system monitoring, resource policies, storage, Windows integration and the native desktop interface.

Background components are intended to run only when necessary.

## Performance Targets

| Metric                  | Engineering Target               |
| ----------------------- | -------------------------------- |
| Background agent memory | Under 10 MB where feasible       |
| Idle CPU usage          | Under 0.1% where feasible        |
| Inactive audit scanner  | No resident process              |
| Telemetry               | None                             |
| Internet requirement    | None for core features           |
| Database                | Local storage                    |
| Kernel driver           | Not required for initial release |

These are development targets, not verified benchmark results.

Actual measurements will be published as development progresses.

## Development Roadmap

- [ ] Phase 0 — Environment and architecture
- [ ] Phase 1 — Windows system scanning engine
- [ ] Phase 2 — Snapshots and application attribution
- [ ] Phase 3 — Native desktop interface
- [ ] Phase 4 — Memory Detective
- [ ] Phase 5 — Memory Guard
- [ ] Phase 6 — Installation Footprint
- [ ] Phase 7 — Safe optimization and restoration
- [ ] Phase 8 — Power Detective
- [ ] Phase 9 — Performance testing and packaging
- [ ] Version 1.0 — First stable public release

## System Requirements

Target platforms:

- Windows 10 or Windows 11.
- 64-bit processor.
- Administrator privileges only for operations that require them.

Minimum hardware requirements will be determined through testing.

## Building from Source

### Prerequisites

- Rust stable toolchain.
- Cargo.
- Git.
- Microsoft Visual Studio C++ Build Tools.
- Windows SDK.

### Build

Once the initial Cargo workspace is available, run the following commands from the repository root:

```powershell
cargo check --workspace
cargo build --workspace --release
```

### Run Tests

```powershell
cargo test --workspace
```

### Code Formatting

```powershell
cargo fmt --all
```

### Static Analysis

```powershell
cargo clippy --workspace --all-targets
```

Additional build and launch instructions will be provided as the application develops.

## Safety

FOOTPRINT is designed to avoid destructive system modifications.

The project will not intentionally:

- Disable Windows Defender or antivirus protection.
- Disable Windows Firewall.
- Disable essential Windows services.
- Modify undocumented kernel memory structures.
- Artificially reserve memory to manipulate RAM statistics.
- Repeatedly clear standby memory for cosmetic improvements.
- Automatically terminate applications containing unsaved work.
- Apply unsafe memory restrictions to protected processes.

Resource management features will be introduced gradually after testing.

## Privacy

FOOTPRINT is designed around local-first operation.

- No telemetry.
- No mandatory accounts.
- No cloud-based monitoring.
- No advertising.
- No selling user information.
- Local resource history and configuration storage.

Diagnostic reports are intended to remain under the user's control.

## Technical References

- [Microsoft Windows Rust bindings](https://github.com/microsoft/windows-rs)
- [Windows Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)
- [Windows Memory Management](https://learn.microsoft.com/en-us/windows/win32/memory/about-memory-management)
- [Slint](https://slint.dev/)
- [Rust](https://www.rust-lang.org/)

## Contributing

FOOTPRINT is currently in early development.

Future contributions are welcome in areas including:

- Rust development.
- Windows systems programming.
- UI/UX design.
- Performance benchmarking.
- Security reviews.
- Bug reporting.
- Documentation.
- Compatibility testing.

All contributions should prioritize performance, reliability, privacy and system safety.

## Project Status

**Early development — Pre-alpha**

FOOTPRINT is currently being developed from the ground up. Features described in this README represent the planned project scope unless explicitly marked as completed.

The application is not yet recommended for production use.

## License

The project is intended to be open source. The final license will be selected before public distribution.

## Acknowledgements

Inspired by the Rust ecosystem, open-source Windows utilities and the belief that modern desktop software should be fast, transparent and respectful of system resources.

---

**FOOTPRINT**

Built with Rust. Designed for Windows. Focused on performance.

*Less background noise. More control.*

If you believe Windows deserves better resource management, consider starring this repository and following its development.
