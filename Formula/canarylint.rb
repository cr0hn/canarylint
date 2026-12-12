class Canarylint < Formula
  desc "Fast linter for common mistakes in Python AI agents"
  homepage "https://github.com/cr0hn/canarylint"
  license "MIT"
  depends_on :macos

  on_arm do
    on_macos do
      url "https://github.com/cr0hn/canarylint/releases/download/v0.1.2/canarylint-v0.1.2-aarch64-apple-darwin.tar.gz"
      sha256 "859eaf892f9fdc078c5a3947d0420aa41c00b50f5c12671982b35add6ff1c94e"
    end
  end

  on_intel do
    on_macos do
      url "https://github.com/cr0hn/canarylint/releases/download/v0.1.2/canarylint-v0.1.2-x86_64-apple-darwin.tar.gz"
      sha256 "2012280592acc30cc054b35f408826bf97c4316ffbf5afc32359c049070d6777"
    end
  end

  def install
    bin.install "canarylint"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/canarylint --version")
  end
end
