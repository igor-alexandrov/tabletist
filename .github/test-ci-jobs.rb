# Guard against silently dropping a suite when regrouping CI jobs.
require "uri"
require "yaml"

jobs = YAML.safe_load_file(File.join(__dir__, "workflows/ci.yml")).fetch("jobs")
platforms = jobs.dig("test", "strategy", "matrix", "os")
abort "Missing platform tests" unless platforms.sort == %w[macos-latest ubuntu-latest windows-latest]
mac = jobs.dig("standalone-macos", "strategy", "matrix", "os")
windows = jobs.dig("standalone-windows", "strategy", "matrix", "os")
abort "Missing native macOS tests" unless mac.sort == %w[macos-15-intel macos-latest]
abort "Missing native Windows tests" unless windows.sort == %w[windows-11-arm windows-latest]
expected_jobs = %w[integration-build quality standalone standalone-macos standalone-windows test]
abort "Unexpected CI jobs" unless jobs.keys.sort == expected_jobs

# The background service's processes run on every platform.
processes = jobs.dig("test", "steps").find { |step| step.fetch("run", "").match?(/service-fixture --test service$/) }
abort "Missing service process tests" unless processes && !processes.key?("if")
# With the core alone, the dependencies' features differ from the workspace
# tests' before it, and with another profile their build does: DuckDB is
# compiled again.
reuses = processes["run"].include?(" --workspace --features tabletist-core/service-fixture ") && !processes["run"].match?(/ -p | --package/)
abort "Service processes must reuse the workspace build" unless reuses
abort "Service processes need a time limit" unless processes["timeout-minutes"] == 30
# Both commands start with the driver expression. Compare the profile
# after the workspace flags, so matching drivers cannot mask a mismatch.
driver = "${{ runner.os == 'Linux' && 'cargo' || 'mbx' }}"
prefix = "#{driver} test --locked --workspace --all-targets "
workspace = jobs.dig("test", "steps").find { |step| step["run"]&.start_with?(prefix) }
profile = workspace && workspace["run"].delete_prefix(prefix)
unless profile&.start_with?("${{") && processes["run"].start_with?("#{driver} test --locked #{profile} --workspace ")
  abort "Service processes must use the workspace tests' driver and profile"
end

# Each platform runs the whole workspace once: Linux through nextest, the
# others through mbx test. The steps are compared whole, so neither can
# gain a filter, a looser condition or continue-on-error.
profile = "${{ runner.os != 'Windows' && '--config .github/ci-tests.toml' || '' }}"
linux = {
  "name" => "Workspace tests (Linux)",
  "if" => "runner.os == 'Linux'",
  "run" => "bash scripts/test-fast.sh --ci"
}
native = {
  "name" => "Workspace tests (macOS and Windows)",
  "if" => "runner.os != 'Linux'",
  "run" => "#{prefix}#{profile}",
  "env" => {
    "TABLETIST_TEST_PROGRAM" =>
      "${{ github.workspace }}/target/debug/tabletist${{ runner.os == 'Windows' && '.exe' || '' }}"
  }
}
steps = jobs.dig("test", "steps")
abort "Unexpected Linux workspace tests" unless steps.count(linux) == 1
abort "Unexpected macOS and Windows workspace tests" unless steps.count(native) == 1
abort "The test job must run and fail on its own" if %w[if env defaults continue-on-error].any? { |key| jobs["test"].key?(key) }
abort "Service processes must use the workspace tests' profile" unless processes["run"].include?(profile)

install = steps.index { |step| step["name"] == "Install cargo-nextest" }
abort "Linux must install nextest before its tests" unless install && install < steps.index(linux) && steps[install]["if"] == linux["if"]
[
  'dir="$RUNNER_TEMP/cargo-nextest"',
  "/cargo-nextest-0.9.154/cargo-nextest-0.9.154-x86_64-unknown-linux-gnu.tar.gz",
  "4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31  $dir/nextest.tar.gz\" | sha256sum --check --strict"
].each do |text|
  abort "The nextest install lacks #{text}" unless steps[install]["run"].include?(text)
end

# What --ci stands for: the shared profile, and every test unfiltered.
script = File.readlines(File.join(__dir__, "../scripts/test-fast.sh")).map(&:strip)
[
  "tests=(--locked --workspace --all-targets)",
  "tests+=(--config .github/ci-tests.toml)",
  'program=$(cargo test "${tests[@]}" --no-run --message-format=json-render-diagnostics |',
  'cargo nextest run "${tests[@]}" --config-file scripts/test-fast.toml --profile fast --no-tests=fail'
].each do |line|
  abort "scripts/test-fast.sh lacks #{line}" unless script.count(line) == 1
end
abort "scripts/test-fast.sh must run nextest once" unless script.count { |line| line.start_with?("cargo nextest") } == 1
if File.read(File.join(__dir__, "../scripts/test-fast.toml")).match?(/^\s*default-filter\b/)
  abort "scripts/test-fast.toml must leave no test out"
end

quality = jobs.dig("quality", "steps").filter_map { |step| step["run"] }.join("\n").lines.map(&:strip)
["assets/i18n/update.sh --check", "assets/i18n/update_test.sh"].each do |command|
  abort "Missing #{command}" unless quality.include?(command)
end

# The matrix only gives native coverage when each runner executes its workload.
{ "standalone-macos" => "standalone-macos.sh", "standalone-windows" => "standalone-windows.ps1" }.each do |name, script|
  job = jobs.fetch(name)
  abort "#{name} must run on its matrix OS" unless job["runs-on"] == '${{ matrix.os }}'
  unless job.fetch("steps").any? { |step| step["run"]&.strip == "packaging/ci/#{script}" }
    abort "#{name} must run #{script}"
  end
end

# A missing URL makes the corresponding integration tests skip and pass.
suites = jobs.dig("integration-build", "steps").flat_map do |step|
  env = step.fetch("env", {})
  step.fetch("run", "").scan(/^bash \.github\/integration\.sh (\S+)$/).flatten.map do |name|
    case name
    when "ssh"
      abort "Missing SSH agent coverage" unless env["TABLETIST_TEST_SSH_AGENT"] == "1"
      [name, URI(env.fetch("TABLETIST_TEST_SSH_URL")).port]
    when "postgres"
      [name, URI(env.fetch("TABLETIST_TEST_PG_URL")).port]
    when "mysql", "mariadb"
      [name, URI(env.fetch("TABLETIST_TEST_MYSQL_URL")).port]
    when "proposals"
      abort "Missing strict proposals" unless env["TABLETIST_TEST_PROPOSALS_STRICT"] == "1"
      url = env.fetch("TABLETIST_TEST_MYSQL_URL")
      [name, URI(url).port, URI(url).user, env["TABLETIST_TEST_MYSQL_PARTIAL_REVOKES_URL"] == url]
    when "service"
      url = env["TABLETIST_TEST_PG_URL"]
      next [name, URI(url).port] if url
      abort "Missing strict service proposals" unless env["TABLETIST_TEST_PROPOSALS_STRICT"] == "1"
      url = URI(env.fetch("TABLETIST_TEST_MYSQL_URL"))
      [name, url.port, url.user]
    else
      name
    end
  end
end

expected = [
  "build", ["ssh", 52222], "ssh-agent", ["postgres", 55432], ["service", 55432],
  ["mysql", 53306], ["proposals", 53306, "root", false], ["service", 53306, "root"],
  ["proposals", 53306, "root", true],
  ["mariadb", 53307], ["proposals", 53307, "root", false], ["service", 53307, "root"]
]
abort "Unexpected integration suites #{suites.inspect}" unless suites == expected

# Each native job must derive its override from its own restored target,
# before any tests, Clippy or nested Cargo commands can compile DuckDB.
jobs.each do |name, job|
  steps = job.fetch("steps")
  prepare = steps.index { |s| s["run"] == "bash .github/standalone-duckdb.sh" }
  unless %w[standalone-macos standalone-windows].include?(name)
    abort "Unexpected DuckDB override in #{name}" if prepare
    next
  end
  restore = steps.index { |s| s["uses"]&.start_with?("Swatinem/rust-cache@") }
  first_build = steps.index { |s| s["run"]&.match?(%r{cargo |packaging/ci/}) }
  unless restore && prepare && first_build && restore < prepare && prepare < first_build
    abort "#{name} must prepare DuckDB after restore and before the first build"
  end
end
