# Check the workflow steps so new caches follow the same rules.
require "yaml"

main = "github.ref == 'refs/heads/main'"
Dir.glob(File.join(__dir__, "workflows", "*.yml")).each do |path|
  workflow = File.basename(path)
  YAML.safe_load_file(path).fetch("jobs").each do |job, config|
    config.fetch("steps", []).each do |step|
      action = step.fetch("uses", "").partition("@").first.downcase
      inputs = step.fetch("with", {})
      where = "#{workflow} / #{job} / #{action}"
      case action
      when "actions/setup-node"
        abort "#{where} must split cache restore and save" if inputs.key?("cache")
      when "actions/cache", "actions/cache/restore", "actions/cache/save", "swatinem/rust-cache"
        abort "#{where} caches release inputs" if workflow == "release.yml"
        abort "#{where} must split cache restore and save" if action == "actions/cache"
        if action == "actions/cache/save"
          unless step["if"] == "#{main} && steps.npm.outputs.cache-hit != 'true'"
            abort "#{where} must save only on main after a miss"
          end
        else
          abort "#{where} must restore on PRs" if step.key?("if") || inputs["lookup-only"]
          if action == "swatinem/rust-cache" && inputs["save-if"] != "${{ #{main} }}"
            abort "#{where} must save only on main"
          end
        end
      end
    end
  end
end
