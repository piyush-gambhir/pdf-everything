import { consoleToolUrl } from '@/lib/links';
import { TOOL_GROUPS } from '@/lib/tools';

export function ToolTables() {
  return TOOL_GROUPS.map((group) => (
    <section key={group.label}>
      <h2 id={group.label.toLowerCase().replace(' ', '-')}>{group.label}</h2>
      <div className="overflow-x-auto">
        <table>
          <thead>
            <tr>
              <th>Tool</th>
              <th>What it does</th>
              <th>Endpoint</th>
            </tr>
          </thead>
          <tbody>
            {group.tools.map((tool) => (
              <tr key={tool.id}>
                <td className="whitespace-nowrap">
                  <a href={consoleToolUrl(tool.id)}>{tool.title}</a>
                </td>
                <td>{tool.description}</td>
                <td className="whitespace-nowrap">
                  <code>/api/v1/{tool.endpoint}</code>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  ));
}
