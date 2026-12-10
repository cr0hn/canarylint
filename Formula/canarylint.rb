class Canarylint < Formula
  desc "Fast linter for common mistakes in Python AI agents"
  homepage "https://github.com/cr0hn/canarylint"
  license "MIT"
  depends_on :macos

  on_arm do
    on_macos do
      url "https://github.com/cr0hn/canarylint/releases/download/v0.1.0/canarylint-v0.1.0-aarch64-apple-darwin.tar.gz"
      sha256 "bba1711e08e01dcc780ecf15aca551c7a26614d81f795c260c97b9c473ef2cf2"
    end
  end

  on_intel do
    on_macos do
      url "https://github.com/cr0hn/canarylint/releases/download/v0.1.0/canarylint-v0.1.0-x86_64-apple-darwin.tar.gz"
      sha256 "19148727b9208294d373ef8f827fcd0c11aacf2fb65a320082651a376df63a6d"
    end
  end

  def install
    bin.install "canarylint"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/canarylint --version")
  end
end
