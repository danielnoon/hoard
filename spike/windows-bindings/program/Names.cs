using System.Reflection;

namespace Bindings;

/// The generated names that read badly or collide, for core.md's list.
static class Names {
    /// The namespaces a program has without asking, and the ones a WinUI page adds.
    static readonly string[] Implicit = [
        "System", "System.Collections.Generic", "System.IO", "System.Linq",
        "System.Net.Http", "System.Threading", "System.Threading.Tasks",
    ];

    public static void Print(Report report) {
        Assembly[] ours = [typeof(Names).Assembly];
        var generated = ours.SelectMany(a => a.GetTypes())
            .Where(t => t.Namespace is "Hoard.Core" or "Hoard.Spike" && !t.Name.StartsWith('<'))
            .ToArray();
        report.Note($"{generated.Length} types generated");

        var known = new[] { typeof(object).Assembly, typeof(System.Net.Http.HttpClient).Assembly, typeof(Enumerable).Assembly, typeof(HashSet<>).Assembly }
            .SelectMany(a => a.GetExportedTypes())
            .Where(t => Implicit.Contains(t.Namespace))
            .ToLookup(t => t.Name);
        foreach (var type in generated.Where(t => !t.IsNested && !t.Name.StartsWith("FfiConverter"))) {
            if (known.Contains(type.Name)) report.Note($"name: {type.FullName} is also {known[type.Name].First().FullName}");
        }
        foreach (var twice in generated.Where(t => !t.IsNested).GroupBy(t => t.Name).Where(g => g.Count() > 1)) {
            if (!twice.Key.StartsWith("FfiConverter")) report.Note($"name: {twice.Key} is in both namespaces");
        }
        foreach (var type in generated) {
            foreach (var property in type.GetProperties(BindingFlags.Public | BindingFlags.Instance | BindingFlags.DeclaredOnly)) {
                if (property.Name == type.Name + "Value") report.Note($"name: {type.FullName}.{property.Name}, renamed from its variant's own name");
            }
            foreach (var method in type.GetMethods(BindingFlags.Public | BindingFlags.Instance | BindingFlags.DeclaredOnly)) {
                if (method.Name.EndsWith("ClassMethod")) report.Note($"name: {type.FullName}.{method.Name}, renamed from its class's own name");
            }
            if (typeof(Exception).IsAssignableFrom(type)) {
                foreach (var field in type.GetFields(BindingFlags.Public | BindingFlags.Instance | BindingFlags.DeclaredOnly)) {
                    if (typeof(Exception).GetProperties().Any(p => string.Equals(p.Name, field.Name, StringComparison.OrdinalIgnoreCase))) {
                        report.Note($"name: {type.FullName}.{field.Name} beside Exception's own");
                    }
                }
            }
        }
    }
}
