# Guard against silently dropping a suite when regrouping CI jobs.
require "uri"
require "yaml"

jobs = YAML.safe_load_file(File.join(__dir__, "workflows/ci.yml")).fetch("jobs")
# Keep the existing check names. Only macOS workspace tests use Blacksmith in CI.
runner = "${{ matrix.os == 'macos-latest' && 'blacksmith-6vcpu-macos-latest' || matrix.os }}"
abort "Unexpected workspace test runner" unless jobs.dig("test", "runs-on") == runner
jobs.except("test").each do |name, job|
  abort "#{name} must stay on GitHub" if job.fetch("runs-on").include?("blacksmith")
end

release = YAML.safe_load_file(File.join(__dir__, "workflows/release.yml")).fetch("jobs")
abort "Unexpected universal binary runner" unless release.dig("macos-build", "runs-on") == "blacksmith-6vcpu-macos-latest"
abort "Apple signing must stay on GitHub" unless release.dig("macos", "runs-on") == "macos-latest"

platforms = jobs.dig("test", "strategy", "matrix", "os")
abort "Missing platform tests" unless platforms.sort == %w[macos-latest ubuntu-latest windows-latest]
mac = jobs.dig("standalone-macos", "strategy", "matrix", "os")
windows = jobs.dig("standalone-windows", "strategy", "matrix", "os")
abort "Missing native macOS tests" unless mac.sort == %w[macos-15-intel macos-latest]
abort "Missing native Windows tests" unless windows.sort == %w[windows-11-arm windows-latest]
%w[standalone-macos startup].each do |name|
  matrix = jobs.dig(name, "strategy", "matrix")
  unless matrix["event"] == ['${{ github.event_name }}'] &&
         matrix["exclude"] == [{ "os" => "macos-15-intel", "event" => "pull_request" }]
    abort "#{name} must skip Intel Macs only on pull requests"
  end
end
expected_jobs = %w[integration-build quality standalone standalone-macos standalone-windows startup test]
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

# Login start is tried with each system's own service manager, and only by
# the scripts that refuse a machine in use.
startup = jobs.fetch("startup")
abort "startup must run on its matrix OS" unless startup["runs-on"] == '${{ matrix.os }}'
abort "Missing native startup tests" unless startup.dig("strategy", "matrix", "os").sort == (platforms + ["macos-15-intel"]).sort
{ "Linux" => "startup-linux.sh", "macOS" => "startup-macos.sh", "Windows" => "startup-windows.ps1" }.each do |os, script|
  step = startup.fetch("steps").find { |s| s["run"]&.start_with?("packaging/ci/#{script} ") }
  unless step && step["if"] == "runner.os == '#{os}'" && step.dig("env", "TABLETIST_STARTUP_DISPOSABLE") == "1"
    abort "startup must run #{script} on #{os}"
  end
end
marked = jobs.select { |_, job| job.fetch("steps").any? { |s| s.fetch("env", {}).key?("TABLETIST_STARTUP_DISPOSABLE") } }
abort "Only the startup job may change login configuration" unless marked.keys == ["startup"]

# A missing URL makes the corresponding integration tests skip and pass.
suites = jobs.dig("integration-build", "steps").flat_map do |step|
  env = step.fetch("env", {})
  step.fetch("run", "").scan(/^bash \.github\/integration\.sh (\S+)$/).flatten.map do |name|
    case name
    when "ssh"
      abort "Missing SSH agent coverage" unless env["TABLETIST_TEST_SSH_AGENT"] == "1"
      [name, URI(env.fetch("TABLETIST_TEST_SSH_URL")).port]
    when "clickhouse"
      urls = %w[CLICKHOUSE_URL CLICKHOUSE_HTTPS_URL SSH_URL].map { |url| URI(env.fetch("TABLETIST_TEST_#{url}")) }
      [name, *urls.map { |url| [url.scheme, url.port] }]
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
# Its tunnel test needs the SSH server, so it comes after the SSH suites.
expected.insert(expected.index("ssh-agent") + 1, ["clickhouse", ["http", 58123], ["https", 58443], ["ssh", 52222]])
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
