# Security policy

agentcanary reads Python source and never executes or imports the code it scans.

To report a vulnerability (for example a crash or unbounded resource use on crafted input, or a
way to make the scanner run scanned code), do not open a public issue. Email
daniel@danielalfocea.com with the version (`agentcanary --version`), a minimal input that
reproduces it and the impact you see. You will get an answer within a few days.

A false positive or a missed finding is not a vulnerability: open a normal issue.
